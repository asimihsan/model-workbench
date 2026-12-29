"""Static learning documentation, adapted from SheepText's Furo structure."""

import os
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
sys.path.insert(0, str(Path(__file__).parent / "_ext"))
project = "Model Workbench"
author = "Asim Ihsan"
extensions = ["myst_parser", "workbench_examples"]
html_theme = "furo"
html_title = "Model Workbench"
html_static_path = ["_static"]
html_css_files = ["workbench.css"]
exclude_patterns: list[str] = []
nitpicky = True
myst_enable_extensions = ["colon_fence", "substitution"]
source_byte_limit = int((ROOT / "source-limit.bytes").read_text(encoding="utf-8"))
myst_substitutions = {"source_limit": f"{source_byte_limit // 1024:,} KiB"}
html_theme_options = {"source_repository": None}
html_context = {"build_revision": os.environ.get("WORKBENCH_BUILD_REVISION", "local")}

html_js_files = [("rollback.js", {"type": "module"})]
