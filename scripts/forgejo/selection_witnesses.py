"""Independent witness checks for public publishing and routing fixtures."""

from itertools import product
from typing import Any

type JsonObject = dict[str, Any]


def require(condition: object, message: str) -> None:
    if not condition:
        raise ValueError(message)


def verify_publication(instance: JsonObject) -> None:
    teams = ("News", "Books", "Sports", "Arts", "Science", "Travel")
    operations = ("Publish", "Review", "Stage", "Archive", "Read", "Edit")
    labels = {f"Granted({team}, {op})": (team, op) for team, op in product(teams, operations)}
    scope = instance.get("scope", {})
    require(
        set(scope.get("Team", ())) == set(teams)
        and set(scope.get("Operation", ())) == set(operations)
        and set(scope.get("Grant", ())) == set(labels),
        "wrong publication scope",
    )
    [binding] = instance["bindings"]
    require(
        binding["name"] == "grants" and binding["value"]["kind"] == "set", "wrong grants binding"
    )
    grants = set()
    for grant in binding["value"]["value"]:
        require(grant["kind"] == "atom" and grant["value"]["sort"] == "Grant", "wrong grant type")
        pair = labels[grant["value"]["name"]]
        require(pair not in grants, "duplicate grant")
        grants.add(pair)
    for team in teams:
        require(
            (team, "Publish") not in grants or (team, "Review") in grants,
            "publication without review",
        )
        require(
            (team, "Review") not in grants or (team, "Stage") in grants, "review without staging"
        )


def verify_routing(instance: JsonObject, scenario: str, target: bool) -> None:
    def atom(value: JsonObject, sort: str) -> str:
        require(value["kind"] == "atom" and value["value"]["sort"] == sort, "wrong routing atom")
        name: str = value["value"]["name"]
        return name

    def pairs(binding: str, left: str, right: str) -> set[tuple[str, str]]:
        value = bindings[binding]
        require(value["kind"] == "set", "wrong routing relation")
        result = set()
        for pair in value["value"]:
            require(pair["kind"] == "record", "wrong routing tuple")
            a, b = pair["value"]
            result.add((atom(a, left), atom(b, right)))
        require(len(result) == len(value["value"]), "duplicate routing tuple")
        return result

    width = 2 if scenario == "Tiny" else 4
    guarded = scenario != "Permissive"
    relays = [f"r{index}" for index in range(1, width + 1)]
    workers = [f"w{index}" for index in range(1, width + 1)]
    require(
        instance["scope"] == {"Customer": ["customer"], "Relay": relays, "Worker": workers},
        "wrong routing scope",
    )
    bindings = {item["name"]: item["value"] for item in instance["bindings"]}
    require(
        len(instance["bindings"]) == 6
        and bindings["guarded"] == {"kind": "bool", "value": guarded},
        "wrong routing policy or binding count",
    )
    allowed = pairs("allowed", "Relay", "Worker")
    require(allowed == set(zip(relays, workers, strict=True)), "wrong allowed routes")
    require(pairs("connections", "Customer", "Relay") == {("customer", "r1")}, "wrong connection")
    routes = pairs("routes", "Relay", "Worker")
    require(routes <= allowed, "routing witness uses an excluded route")
    require(bindings["healthy"]["kind"] == "map", "wrong health map")
    entries = bindings["healthy"]["value"]
    health = {atom(key, "Worker"): value for key, value in entries}
    require(
        len(entries) == width
        and set(health) == set(workers)
        and all(
            value["kind"] == "bool" and isinstance(value["value"], bool)
            for value in health.values()
        ),
        "invalid worker health bindings",
    )
    require(
        not guarded or all(health[worker]["value"] for _, worker in routes),
        "route uses an unhealthy worker",
    )
    destination = atom(bindings["destination"], "Worker")
    require(destination in health, "invalid destination")
    require(
        (("r1", destination) in routes and not health[destination]["value"]) == target,
        "configuration disagrees with the routing oracle",
    )
