"""Cross-check the scope and verdicts of the public worker routing benchmark."""

from dataclasses import dataclass
from itertools import product
from pathlib import Path

from structural_control_types import AlloyRunner, ModelChecker

SOURCE = Path(__file__).resolve().parents[2] / "examples/structural-proof/routing.model"


@dataclass(frozen=True)
class Case:
    scenario: str
    workers: int
    guarded: bool
    legal: int
    matching: int


CASES = (
    Case("Tiny", 2, True, 18, 0),
    Case("Guarded", 4, True, 324, 0),
    Case("Permissive", 4, False, 1024, 64),
)


def counts(case: Case) -> tuple[int, int]:
    legal = matching = 0
    health_tables = tuple(product((False, True), repeat=case.workers))
    # The allowed links form a diagonal. One bit per relay determines whether
    # its one permitted link is installed. Only the first relay is connected.
    for links, healthy in product(health_tables, repeat=2):
        if case.guarded and any(
            installed and not ready for installed, ready in zip(links, healthy, strict=True)
        ):
            continue
        for destination, ready in enumerate(healthy):
            legal += 1
            matching += int(destination == 0 and links[0] and not ready)
    return legal, matching


def controls(
    directory: Path,
    probe: Path | None,
    *,
    check_model: ModelChecker,
    run_alloy: AlloyRunner | None,
) -> None:
    definitions = [
        "one sig Customer {}",
        "abstract sig Relay {}",
        "one sig R1, R2 extends Relay {}",
        "lone sig R3, R4 extends Relay {}",
        "abstract sig Worker {}",
        "one sig W1, W2 extends Worker {}",
        "lone sig W3, W4 extends Worker {}",
        "one sig Network { connections: Customer -> Relay, routes: Relay -> Worker,",
        "    healthy: set Worker, destination: one Worker }",
        "pred legal {",
        "    Network.connections = Customer -> R1",
        "    Network.routes in (R1->W1) + (R2->W2) + (R3->W3) + (R4->W4)",
        "}",
        "pred guarded { all r: Relay, w: Worker |",
        "    r->w in Network.routes implies w in Network.healthy }",
        "pred offlineRoute {",
        "    Network.destination not in Network.healthy",
        "    Customer->Network.destination in (Network.connections).(Network.routes)",
        "}",
    ]
    expected: dict[str, bool] = {}
    for case in CASES:
        legal, matching = counts(case)
        if (legal, matching) != (case.legal, case.matching):
            raise ValueError(f"Unexpected routing oracle counts for {case.scenario}")

        if probe is not None:
            check_model(
                probe,
                SOURCE,
                range(legal),
                range(matching),
                exact_counts=True,
                scenario=case.scenario,
                property_name="OfflineRoute",
            )

        fact = "legal and guarded" if case.guarded else "legal"
        scope = f"exactly 1 Customer, exactly {case.workers} Relay, exactly {case.workers} Worker"
        for phase, predicate, satisfiable in (
            ("Facts", fact, bool(legal)),
            ("Target", f"{fact} and offlineRoute", bool(matching)),
        ):
            label = f"{case.scenario}{phase}"
            definitions.append(f"{label}: run {{ {predicate} }} for {scope}")
            expected[label] = satisfiable
    if run_alloy is not None:
        run_alloy(directory, "worker-routing-policy", definitions, expected)
