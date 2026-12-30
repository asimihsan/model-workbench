# SPDX-License-Identifier: MPL-2.0
"""Generate independent order partitions with two guarantees per order."""

import argparse

PREFIX = """// SPDX-License-Identifier: MPL-2.0
model PartitionedOutboxBatch {
  enum Stage { New, Queued, Sent, Acknowledged }
  enum Count { Zero, Once, Twice }
"""

OPERATIONS = """  action place{i}() when order{i} == New {{
    order{i} := Queued
  }}

  action deliver{i}() when order{i} == Queued or order{i} == Sent {{
    order{i} := Sent
    effects{i} := if marker{i} then effects{i} else if effects{i} == Zero then Once else Twice
    marker{i} := true
  }}

  action acknowledge{i}() when order{i} == Sent {{
    order{i} := Acknowledged
  }}

  invariant AtMostOnce{i} = effects{i} != Twice
  invariant NoEffectBeforeDelivery{i} =
    (order{i} == New or order{i} == Queued) implies effects{i} == Zero
"""


def properties(orders: int) -> tuple[str, ...]:
    return tuple(
        f"{guarantee}{i}"
        for i in range(1, orders + 1)
        for guarantee in ("AtMostOnce", "NoEffectBeforeDelivery")
    )


def generate(orders: int) -> str:
    if not 1 <= orders <= 10:
        raise ValueError("choose between one and ten orders")
    ids = range(1, orders + 1)
    fields = "".join(
        f"  var order{i}: Stage\n  var effects{i}: Count\n  var marker{i}: Bool\n" for i in ids
    )
    initial = "\n    and ".join(
        f"order{i} == New and effects{i} == Zero and not marker{i}" for i in ids
    )
    actions = "\n".join(OPERATIONS.format(i=i) for i in ids)
    checks = "".join(f"  check {name} in Deployment expect holds\n" for name in properties(orders))
    return (
        f"{PREFIX}{fields}\n  init {{\n    {initial}\n  }}\n\n{actions}"
        f"\n  scenario Deployment {{}}\n{checks}}}\n"
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("orders", type=int, choices=range(1, 11))
    args = parser.parse_args()
    print(generate(args.orders), end="")


if __name__ == "__main__":
    main()
