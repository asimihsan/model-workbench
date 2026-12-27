"""Cross-check a quantified grant table with a row oracle and exact-scope Alloy."""

from itertools import pairwise, product
from pathlib import Path

from structural_control_types import AlloyRunner, ModelChecker


def controls(
    directory: Path,
    probe: Path | None,
    *,
    check_model: ModelChecker,
    run_alloy: AlloyRunner | None = None,
) -> None:
    definitions = [
        "sig Team {}",
        "abstract sig Op {}",
        "one sig Publish, Review, Stage extends Op {}",
        "sig Other extends Op {}",
        "one sig Policy { grants: Team -> Op }",
        "pred PublishRule { all t: Team | t->Publish in Policy.grants implies t->Review in Policy.grants }",
        "pred ReviewRule { all t: Team | t->Review in Policy.grants implies t->Stage in Policy.grants }",
        "pred Valid { all t: Team | t->Publish in Policy.grants implies t->Stage in Policy.grants }",
    ]
    expected = {}
    for teams, width, removed, legal_count, violating_count in [
        (4, 4, None, 4096, 0),
        (6, 4, None, 262144, 0),
        (6, 6, None, 1073741824, 0),
        (4, 4, 0, 20736, 10736),
        (4, 4, 1, 20736, 10736),
    ]:
        name = f"Table{teams}x{width}Rule{removed}"
        rows = [
            (publish, stage)
            for publish, review, stage, *_ in product((False, True), repeat=width)
            if (removed == 0 or not publish or review) and (removed == 1 or not review or stage)
        ]
        legal = len(rows) ** teams
        valid = sum(not publish or stage for publish, stage in rows) ** teams
        if (legal, legal - valid) != (legal_count, violating_count):
            raise ValueError(f"Unexpected independent row counts for {name}")

        table = directory / f"{name}.model"
        table.write_text(workbench_source(teams, width, removed), encoding="ascii")
        if probe is not None:
            # Only truthiness is needed for these large cases. The exact labeled
            # counts above come independently from the row oracle.
            check_model(probe, table, range(legal), range(legal - valid), universal=True)

        rules = " and ".join(
            rule for index, rule in enumerate(("PublishRule", "ReviewRule")) if index != removed
        )
        for phase, predicate, satisfiable in (
            ("Facts", rules, bool(legal)),
            ("Violation", f"{rules} and not Valid", legal != valid),
        ):
            label = name + phase
            definitions.append(
                f"{label}: run {{ {predicate} }} for exactly {teams} Team, exactly {width} Op"
            )
            expected[label] = satisfiable
    if run_alloy is not None:
        run_alloy(directory, "access-tables", definitions, expected)


def workbench_source(teams: int, width: int, removed: int | None) -> str:
    operations = ["Publish", "Review", "Stage", "Archive", "Read", "Edit"][:width]
    rules = [
        f"  fact Rule{index} = all t in Team: "
        f"(Granted(t, {before}) in grants) implies (Granted(t, {after}) in grants)"
        for index, (before, after) in enumerate(pairwise(operations[:3]))
        if index != removed
    ]
    return "\n".join(
        [
            "model Publishing {",
            f"  enum Team {{ {', '.join(f'Team{index}' for index in range(teams))} }}",
            f"  enum Op {{ {', '.join(operations)} }}",
            "  enum Grant { Granted(Team, Op) }",
            "  const grants: Set<Grant>",
            *rules,
            "  invariant AllRouted = all t in Team:",
            "    (Granted(t, Publish) in grants) implies (Granted(t, Stage) in grants)",
            "  scenario S {}",
            "  check AllRouted in S",
            "}",
        ]
    )
