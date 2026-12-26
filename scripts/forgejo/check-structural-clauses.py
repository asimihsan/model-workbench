"""Check typed finite lowering with independent routing and pinned Z3 oracles."""

import hashlib
import itertools
import json
import subprocess
import sys
import tempfile
from importlib import import_module
from pathlib import Path

z3 = import_module("z3")

Z3_VERSION = "4.15.4"
PAIRS = tuple(itertools.product(range(2), repeat=2))


def invoke(probe, path, mode, witness=None, options=()):
    return subprocess.run(
        [probe, path, "S", "AllRouted", mode, *options],
        input=witness,
        capture_output=True,
        text=True,
        timeout=10,
        check=False,
    )


def solve_dimacs(dimacs):
    header, *lines = dimacs.splitlines()
    marker, format_, variables, count = header.split()
    if (marker, format_) != ("p", "cnf") or len(lines) != int(count):
        raise ValueError("Invalid DIMACS header or clause count")
    atoms = [z3.Bool(f"x{index}") for index in range(int(variables))]
    solver = z3.Solver()
    solver.set(timeout=5_000)
    for line in lines:
        *literals, ending = map(int, line.split())
        if ending != 0 or any(not 1 <= abs(value) <= len(atoms) for value in literals):
            raise ValueError("Invalid DIMACS literal or line terminator")
        solver.add(
            z3.Or(
                *(
                    atoms[value - 1] if value > 0 else z3.Not(atoms[-value - 1])
                    for value in literals
                )
            )
        )
    result = solver.check()
    if result != z3.sat:
        return str(result), None
    model = solver.model()
    return "sat", [z3.is_true(model.eval(atom, model_completion=True)) for atom in atoms]


def check(probe, path, fact, allowed):
    path.write_text(
        "model Routing {\n"
        "  sig Request sig Worker const routes: Rel<Request,Worker>\n"
        f"  fact Allowed = {fact}\n"
        "  predicate AllRouted = all r in Request: any w in Worker: (r,w) in routes\n"
        "  scenario S { scope Request = exactly 2 scope Worker = exactly 2 }\n"
        "  find instance AllRouted in S\n"
        "}\n",
        encoding="ascii",
    )
    possible = [
        {pair for pair, present in zip(PAIRS, bits, strict=True) if present}
        for bits in itertools.product((False, True), repeat=len(PAIRS))
    ]
    admissible = [routes for routes in possible if allowed(routes)]
    matching = [
        routes
        for routes in admissible
        if all(any((request, worker) in routes for worker in range(2)) for request in range(2))
    ]
    for mode, instances in (("facts", admissible), ("target", matching)):
        exported = invoke(probe, path, mode)
        if exported.returncode:
            raise ValueError(f"{mode} export failed: {exported.stderr}")
        result, witness = solve_dimacs(exported.stdout)
        if result != ("sat" if instances else "unsat"):
            raise ValueError(f"Z3 disagreed with exhaustive routing for {fact}, {mode}: {result}")
        if mode == "target" and witness is not None:
            verified = invoke(probe, path, "verify", json.dumps(witness))
            if verified.returncode:
                raise ValueError(f"Typed witness verification failed: {verified.stderr}")
            witness[0] = False
            tampered = invoke(probe, path, "verify", json.dumps(witness))
            oversized = invoke(probe, path, "verify", " " * (128 * 1024 + 1))
            if (
                "assignment does not satisfy" not in tampered.stderr
                or not tampered.returncode
                or "assignment exceeds its byte limit" not in oversized.stderr
                or not oversized.returncode
            ):
                raise ValueError("Typed witness probe accepted a tampered or oversized assignment")

    owned = invoke(probe, path, "owned", options=("1000000",))
    if owned.returncode:
        raise ValueError(f"Owned check failed: {owned.stderr}")
    result = json.loads(owned.stdout)
    expected = "match" if matching else "no_match" if admissible else "no_admissible_configuration"
    if (
        result["schema"] != "model-workbench/structural-solver-probe/v2"
        or result["source_sha256"] != hashlib.sha256(path.read_bytes()).hexdigest()
        or result["scenario"] != "S"
        or result["search_work"] != "1000000"
        or result["property"] != "AllRouted"
        or result["verdict"] != expected
        or (result["assignment"] is None) != (not matching)
    ):
        raise ValueError(f"Owned check disagreed with exhaustive routing for {fact}: {result}")
    if matching and invoke(probe, path, "verify", json.dumps(result["assignment"])).returncode:
        raise ValueError("The owned solution did not verify against the typed routing model")


def main(probe):
    if z3.get_version_string() != Z3_VERSION:
        raise ValueError(f"Expected pinned Z3 {Z3_VERSION}, got {z3.get_version_string()}")
    with tempfile.TemporaryDirectory() as directory:
        path = Path(directory) / "routing.model"
        check(probe, path, "true", lambda routes: True)
        check(
            probe,
            path,
            "all r in Request: all w in Worker: not ((r,w) in routes)",
            lambda routes: not routes,
        )
        check(probe, path, "false", lambda routes: False)
    print(f"Z3 {Z3_VERSION} and the owned solver agreed with exhaustive routing")


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve(strict=True))
