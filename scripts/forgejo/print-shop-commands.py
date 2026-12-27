"""Extract the runnable Print Shop fairness commands from their guide."""

import re
from pathlib import Path


def main() -> None:
    guide = Path("site/docs/models/print-shop.md").read_text(encoding="utf-8")
    _, heading, section = guide.partition("## Which fairness assumptions suffice?")
    blocks = re.findall(r"^```sh\n(.*?)^```$", section, re.MULTILINE | re.DOTALL)
    if not heading or len(blocks) != 3:
        raise SystemExit("expected build, comparison and replay blocks")
    print("\n".join(blocks))


if __name__ == "__main__":
    main()
