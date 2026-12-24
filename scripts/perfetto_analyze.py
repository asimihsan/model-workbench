"""Analyze a retained Instruments CPU capture locally with pinned Perfetto.

Perfetto's XML importer retains stack observations and timestamps, but currently
drops CPU Profiler cycle weights. Cycle-weighted flamegraphs remain in the
original capture; this report never relabels observations as cycles or time.
"""

import argparse
import importlib.metadata
import json
import subprocess
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

from perfetto.common.exceptions import PerfettoException
from perfetto.trace_processor import TraceProcessor, TraceProcessorConfig
from perfetto.trace_processor.platform import PlatformDelegate
from perfetto_heap import analyze_heap
from profile_analyze import digest, verify_identity, verify_recorded_inputs
from profile_resolve_addresses import HEX_FRAME, rewrite_folded, trace_images

SUMMARY_SQL = """
SELECT count(*) AS observations,
       min(ts) AS first_sample_ns, max(ts) AS last_sample_ns,
       count(DISTINCT task_context_id) AS task_contexts,
       count(DISTINCT execution_context_id) AS execution_contexts,
       count(counter_set_id) AS observations_with_counters
FROM __intrinsic_profiler_sample WHERE source = 'instruments'
"""
HOTSPOTS_SQL = """
SELECT f.name AS function, count(*) AS self_observations
FROM __intrinsic_profiler_sample AS s
JOIN stack_profile_callsite AS c ON c.id = s.callsite_id
JOIN stack_profile_frame AS f ON f.id = c.frame_id
WHERE s.source = 'instruments'
GROUP BY f.name ORDER BY self_observations DESC, function LIMIT 30
"""
ATTRIBUTION_SQL = """
WITH RECURSIVE ancestors(sample_id, callsite_id) AS (
  SELECT id, callsite_id FROM __intrinsic_profiler_sample
  WHERE source = 'instruments'
  UNION ALL
  SELECT a.sample_id, c.parent_id FROM ancestors AS a
  JOIN stack_profile_callsite AS c ON c.id = a.callsite_id
  WHERE c.parent_id IS NOT NULL
)
SELECT count(DISTINCT a.sample_id) AS workbench_stack_observations
FROM ancestors AS a
JOIN stack_profile_callsite AS c ON c.id = a.callsite_id
JOIN stack_profile_frame AS f ON f.id = c.frame_id
WHERE f.name LIKE '%model_workbench%'
"""
ERRORS_SQL = """
SELECT name, value, severity FROM stats
WHERE value > 0 AND severity IN ('error', 'fatal')
"""


def resolve_xml(source: Path, destination: Path) -> tuple[int, int]:
    """Resolve only recorded-image UUID matches; retain every row and timestamp."""
    text = source.read_text()
    root = ET.fromstring(text)
    if not any(schema.get("name") == "cpu-profile" for schema in root.iter("schema")):
        raise ValueError("Perfetto analysis requires an Instruments cpu-profile XML export")
    frames = [frame for frame in root.iter("frame") if frame.get("name")]
    addresses = sorted(
        {frame.attrib["name"] for frame in frames if HEX_FRAME.match(frame.attrib["name"])}
    )
    lookup = "\n".join(address + " 1" for address in addresses)
    resolved, unresolved = rewrite_folded(lookup, trace_images(text))
    replacements = {
        address: line.rpartition(" ")[0]
        for address, line in zip(addresses, resolved.splitlines(), strict=True)
    }
    names = [replacements.get(frame.attrib["name"], frame.attrib["name"]) for frame in frames]
    if names:
        demangled = subprocess.run(
            ["rustfilt"],
            input="\n".join(names),
            capture_output=True,
            text=True,
            timeout=30,
            check=True,
        ).stdout.splitlines()
        if len(demangled) != len(frames):
            raise ValueError("Demangler changed the number of XML frame names")
        for frame, name in zip(frames, demangled, strict=True):
            frame.set("name", name)
    # Perfetto's Instruments format detector requires this exact xctrace prefix.
    destination.write_bytes(b'<?xml version="1.0"?>\n' + ET.tostring(root, encoding="utf-8"))
    return sum(1 for _ in root.iter("row")), unresolved


def query(tp: TraceProcessor, sql: str) -> list[dict[str, object]]:
    return [vars(row) for row in tp.query(sql)]


def analyze(capture: Path, out: Path) -> None:
    manifest = json.loads((capture / "manifest.json").read_text())
    if manifest.get("kind") == "jemalloc":
        analyze_heap(capture, out)
        return
    if manifest.get("status") != "passed" or manifest.get("completeness") != "complete":
        raise ValueError(
            "Only complete successful captures can produce an accepted Perfetto report"
        )
    verify_identity(capture, manifest)
    verify_recorded_inputs(capture, manifest)
    source = capture / "cpu-profile.xml"
    expected = manifest.get("artifacts", {}).get("cpu-profile.xml", {}).get("sha256")
    if not expected or digest(source) != expected:
        raise ValueError("CPU XML export is missing or changed since capture")
    out.mkdir(parents=True, exist_ok=True)
    resolved = out / "cpu-profile-resolved.xml"
    xml_rows, unresolved = resolve_xml(source, resolved)
    binary = Path(PlatformDelegate().get_shell_path(None))
    config = TraceProcessorConfig(bin_path=str(binary), load_timeout=30)
    with TraceProcessor(trace=str(resolved), config=config) as tp:
        summary = query(tp, SUMMARY_SQL)[0]
        attribution = query(tp, ATTRIBUTION_SQL)[0]
        hotspots = query(tp, HOTSPOTS_SQL)
        errors = query(tp, ERRORS_SQL)
    observations = summary["observations"]
    if not isinstance(observations, int) or observations == 0:
        raise ValueError("Perfetto imported no Instruments samples")
    if errors:
        raise ValueError(f"Perfetto reported import errors: {errors}")
    if observations != xml_rows:
        raise ValueError(
            f"Perfetto row conservation failed: XML={xml_rows}, imported={observations}"
        )
    if not attribution["workbench_stack_observations"]:
        raise ValueError("Perfetto imported no attributable Workbench stacks")
    for name, sql in {
        "summary": SUMMARY_SQL,
        "hotspots": HOTSPOTS_SQL,
        "attribution": ATTRIBUTION_SQL,
        "errors": ERRORS_SQL,
    }.items():
        (out / (name + ".sql")).write_text(sql.strip() + ";\n")
    report = {
        "schema_version": 1,
        "status": "passed",
        "measurement": "sampled_stack_observations",
        "cycle_weights_preserved_by_native_import": False,
        "timing_authority": False,
        "limitations": [
            "These self-observation counts are not CPU cycles, milliseconds, or allocation bytes.",
            "Use the original capture's cycle-weighted flamegraph for cycle-weighted attribution.",
            "Missing image symbols remain unresolved rather than guessed.",
        ],
        "perfetto_python_version": importlib.metadata.version("perfetto"),
        "trace_processor_sha256": digest(binary),
        "trace_processor_version": subprocess.check_output(
            [str(binary), "--version"], text=True, timeout=10
        ).strip(),
        "input_xml_sha256": digest(source),
        "capture_manifest_sha256": digest(capture / "manifest.json"),
        "source_identity": manifest["identity"],
        "unresolved_unique_addresses": unresolved,
        "summary": summary,
        "attribution": attribution,
        "self_hotspots": hotspots,
        "derived_xml_sha256": digest(resolved),
    }
    (out / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(f"Perfetto imported {observations} real stack observations: {out / 'report.json'}")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("capture", type=Path)
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()
    capture = args.capture.resolve()
    out = args.out.resolve() if args.out else capture / "perfetto"
    try:
        analyze(capture, out)
    except (
        OSError,
        ValueError,
        RuntimeError,
        KeyError,
        subprocess.SubprocessError,
        PerfettoException,
    ) as error:
        out.mkdir(parents=True, exist_ok=True)
        (out / "report.json").write_text(
            json.dumps({"status": "failed", "error": str(error)}, indent=2) + "\n"
        )
        print(f"Perfetto analysis incomplete: {error}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
