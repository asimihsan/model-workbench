"""Exercise the installed Vale and its parsers with the production rules."""

import subprocess
import tempfile
import tomllib
import unittest
from pathlib import Path

import check_prose as prose

WARNING = "There is no denying the sample runs."
SUGGESTION = "Run this command in order to see a trace."


class ValeProbe(unittest.TestCase):
    def test_pinned_vale_is_on_path(self) -> None:
        with (prose.ROOT / "mise.toml").open("rb") as config:
            version = tomllib.load(config)["tools"]["vale"]
        installed = subprocess.check_output(["vale", "--version"], text=True).strip()
        self.assertEqual(installed, f"vale version {version}")

    def test_each_document_format_flags_prose_but_ignores_code(self) -> None:
        templates = {
            "markdown.md": "# Guide\n\n{prose}\n\n```text\n{code}\n```\n",
            "myst.md": "# Guide\n\n{prose}\n\n```{{code-block}} text\n{code}\n```\n",
            "rest.rst": "Guide\n=====\n\n{prose}\n\n.. code-block:: text\n\n   {code}\n",
        }
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            for name, template in templates.items():
                with self.subTest(document=name):
                    # Use the same offending text in prose and in the code control.
                    path = root / name
                    for prose_text, expected in (
                        (
                            f"{WARNING}\n\n{SUGGESTION}",
                            [
                                ("Personal.UnsupportedCertainty", "warning"),
                                ("Personal.Wordiness", "suggestion"),
                            ],
                        ),
                        ("Run the checker.", []),
                    ):
                        path.write_text(
                            template.format(prose=prose_text, code=f"{WARNING} {SUGGESTION}"),
                            encoding="utf-8",
                        )
                        alerts = prose.lint([str(path)]).get(str(path), [])
                        found = [(alert["Check"], alert["Severity"]) for alert in alerts]
                        self.assertCountEqual(found, expected)


if __name__ == "__main__":
    unittest.main()
