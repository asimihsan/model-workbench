"""Cross-check Boolean total-map indexing against labeled finite assignments."""

from collections.abc import Iterator
from pathlib import Path

from structural_control_types import AlloyRunner, ModelChecker

type MapAssignment = tuple[bool, bool, bool]


def cases() -> Iterator[tuple[str, str, str, tuple[MapAssignment, ...]]]:
    switches = (False, True)
    assignments = tuple((key, off, on) for key in switches for off in switches for on in switches)
    yield "Unrestricted", "true", "some Key", assignments
    yield "Impossible", "false", "no Key", ()
    for index, values in enumerate(assignments):
        key, off, on = values
        # Keep the key symbolic in Workbench. Facts constrain the source
        # assignments, so constant-key folding cannot replace the lookup.
        fact = f"key == {str(key).lower()}"
        fact += " and " + ("flags[false]" if off else "not flags[false]")
        fact += " and " + ("flags[true]" if on else "not flags[true]")
        keys = " + ".join(name for name, enabled in (("Off", off), ("On", on)) if enabled)
        alloy = f"Input.key = {'On' if key else 'Off'} and "
        alloy += f"Input.enabled = {keys}" if keys else "no Input.enabled"
        yield f"Pin{index}", fact, alloy, (values,)


def controls(
    directory: Path,
    probe: Path,
    *,
    check_model: ModelChecker,
    run_alloy: AlloyRunner | None,
) -> None:
    alloy_definitions = [
        "abstract sig Key {}",
        "one sig Off, On extends Key {}",
        "one sig Input { key: one Key, enabled: set Key }",
    ]
    alloy_expected = {}
    for name, fact, alloy_fact, admissible in cases():
        facts_query = f"{name}Facts"
        alloy_definitions.append(f"{facts_query}: run {{ {alloy_fact} }} for exactly 2 Key")
        alloy_expected[facts_query] = bool(admissible)
        for suffix, key_expr, alloy_key, inverted in (
            ("Direct", "key", "Input.key", False),
            ("Inverted", "not key", "(Key - Input.key)", True),
        ):
            matching = [
                (key, off, on) for key, off, on in admissible if (off, on)[int(key != inverted)]
            ]
            path = directory / f"symbolic-map-{name}-{suffix}.model"
            path.write_text(
                "model Availability {\n"
                "  const key: Bool\n"
                "  const flags: TotalMap<Bool,Bool>\n"
                f"  fact Allowed = {fact}\n"
                f"  predicate AllRouted = flags[{key_expr}]\n"
                "  scenario S {}\n"
                "  find instance AllRouted in S\n"
                "}\n",
                encoding="ascii",
            )
            check_model(probe, path, admissible, matching, exact_counts=True)
            label = name + suffix
            alloy_definitions.append(
                f"{label}: run {{ ({alloy_fact}) and {alloy_key} in Input.enabled }} for exactly 2 Key"
            )
            alloy_expected[label] = bool(matching)
    if run_alloy is not None:
        run_alloy(directory, "symbolic-maps", alloy_definitions, alloy_expected)
