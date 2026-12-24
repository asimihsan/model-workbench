"""Query real jemalloc pprof checkpoints without converting sampled bytes to peaks."""

import importlib.metadata
import json
import subprocess
from pathlib import Path

from perfetto.trace_processor import TraceProcessor, TraceProcessorConfig
from perfetto.trace_processor.platform import PlatformDelegate
from profile_analyze import digest, verify_identity

TOTAL_SQL = """
SELECT p.sample_type_type, p.sample_type_unit,
       count(s.id) AS stack_samples, coalesce(sum(s.value), 0) AS estimated_live_bytes
FROM __intrinsic_aggregate_profile AS p
LEFT JOIN __intrinsic_aggregate_sample AS s ON p.id = s.aggregate_profile_id
GROUP BY p.id
"""
SITES_SQL = """
WITH RECURSIVE ancestors(sample_id, callsite_id) AS (
  SELECT id, callsite_id FROM __intrinsic_aggregate_sample
  UNION ALL
  SELECT a.sample_id, c.parent_id FROM ancestors AS a
  JOIN stack_profile_callsite AS c ON c.id = a.callsite_id
  WHERE c.parent_id IS NOT NULL
), application_sites AS (
  SELECT DISTINCT a.sample_id, f.name AS function
  FROM ancestors AS a
  JOIN stack_profile_callsite AS c ON c.id = a.callsite_id
  JOIN stack_profile_frame AS f ON f.id = c.frame_id
  WHERE f.name LIKE '%model_workbench%'
)
SELECT a.function, sum(s.value) AS inclusive_estimated_live_bytes
FROM application_sites AS a
JOIN __intrinsic_aggregate_sample AS s ON s.id = a.sample_id
GROUP BY a.function ORDER BY inclusive_estimated_live_bytes DESC, function LIMIT 30
"""
OWNERS_SQL = SITES_SQL.replace(
    "WHERE f.name LIKE '%model_workbench%'", "WHERE f.name IS NOT NULL"
).replace(" LIMIT 30", "")


def analyze_heap(capture: Path, out: Path) -> None:
    manifest = json.loads((capture / "manifest.json").read_text())
    if manifest.get("status") != "passed" or manifest.get("completeness") != "complete":
        raise ValueError("Heap analysis requires a complete successful capture")
    verify_identity(capture, manifest)
    sources = sorted((capture / "heap").glob("*.pb.gz"))
    if not sources:
        raise ValueError("No retained jemalloc pprof checkpoints")
    binary = Path(PlatformDelegate().get_shell_path(None))
    config = TraceProcessorConfig(bin_path=str(binary), load_timeout=30)
    checkpoints = []
    for source in sources:
        relative = str(source.relative_to(capture))
        expected = manifest.get("artifacts", {}).get(relative, {}).get("sha256")
        if not expected or digest(source) != expected:
            raise ValueError(f"Retained heap checkpoint changed: {relative}")
        with TraceProcessor(trace=str(source), config=config) as tp:
            totals = [vars(row) for row in tp.query(TOTAL_SQL)]
            sites = [vars(row) for row in tp.query(SITES_SQL)]
            owners = [vars(row) for row in tp.query(OWNERS_SQL)]
            errors = list(
                tp.query("SELECT name FROM stats WHERE value>0 AND severity IN ('error','fatal')")
            )
        if errors or len(totals) != 1:
            raise ValueError(f"Heap import lacks a complete attributed metric: {relative}")
        metric = totals[0]
        if metric["stack_samples"] and not sites:
            raise ValueError(f"Nonempty heap checkpoint lacks target attribution: {relative}")
        if metric["sample_type_type"] != "inuse_space" or metric["sample_type_unit"] != "bytes":
            raise ValueError(f"Unexpected heap metric/units: {metric}")
        checkpoints.append(
            {
                "file": relative,
                "sha256": digest(source),
                "metric": metric,
                "application_sites": sites,
                "all_function_sites": owners,
            }
        )
    out.mkdir(parents=True, exist_ok=True)
    (out / "heap-totals.sql").write_text(TOTAL_SQL.strip() + ";\n")
    (out / "heap-sites.sql").write_text(SITES_SQL.strip() + ";\n")
    (out / "heap-owners.sql").write_text(OWNERS_SQL.strip() + ";\n")
    report = {
        "schema_version": 1,
        "status": "passed",
        "measurement": "sampled_in_use_heap_at_checkpoints",
        "limitations": [
            "Estimated live bytes at checkpoints are not allocation traffic, exact live bytes, peak heap or RSS.",
            "Inclusive application-site rows overlap and must not be summed.",
            "A checkpoint can miss allocations created and freed between snapshots.",
            "Legacy in-process-symbolized captures can include retained symbolizer caches; inspect all_function_sites before attributing heap to the application.",
            "Offline conversion resolves target binary functions without inline expansion; other image frames retain mappings but can remain unnamed.",
        ],
        "perfetto_python_version": importlib.metadata.version("perfetto"),
        "trace_processor_sha256": digest(binary),
        "trace_processor_version": subprocess.check_output(
            [str(binary), "--version"], text=True, timeout=10
        ).strip(),
        "capture_manifest_sha256": digest(capture / "manifest.json"),
        "source_identity": manifest["identity"],
        "sampling": manifest.get("analysis", {}).get("sampling"),
        "checkpoints": checkpoints,
    }
    (out / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(
        f"Perfetto analyzed {len(checkpoints)} real sampled-heap checkpoints: {out / 'report.json'}"
    )
