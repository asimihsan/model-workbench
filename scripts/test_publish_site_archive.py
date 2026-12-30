"""Check site archive identity without accessing a live release destination."""

import hashlib
import io
import json
import os
import runpy
import tarfile
from contextlib import redirect_stdout
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase
from unittest.mock import MagicMock, Mock, patch

REVISION = "1" * 40
PUBLISHER = Path(__file__).parent / "forgejo" / "publish-site.py"


class SiteArchiveTests(TestCase):
    def archive(self, path: Path, *, revision: str = REVISION) -> str:
        pages = ["index.md", "workbench/index.md", "docs/index.md", "semantics.md"]
        files = dict.fromkeys(pages, b"# Page")
        files.update(
            {name.replace(".md", ".html"): b"<html>Tested site</html>" for name in pages[:-1]}
        )
        files["workbench/build.json"] = json.dumps(
            {
                "revision": revision,
                "artifacts_sha256": {
                    name[10:]: hashlib.sha256(data).hexdigest()
                    for name, data in files.items()
                    if name.startswith("workbench/")
                },
            }
        ).encode()
        files["llms.txt"] = (
            "# Model Workbench\n" + "".join(f"- [Page]({name})\n" for name in pages)
        ).encode()
        files["build.json"] = json.dumps(
            {
                "revision": revision,
                "files": {key: hashlib.sha256(body).hexdigest() for key, body in files.items()},
            }
        ).encode()
        with tarfile.open(path, "w:gz") as archive:
            for name, data in files.items():
                member = tarfile.TarInfo(name)
                member.size = len(data)
                archive.addfile(member, io.BytesIO(data))
        return hashlib.sha256(path.read_bytes()).hexdigest()

    def test_verification_names_exact_archive_after_manifest_check(self) -> None:
        main = runpy.run_path(str(PUBLISHER))["main"]
        with TemporaryDirectory() as directory, patch.dict(os.environ, GITHUB_SHA=REVISION):
            path = Path(directory) / "archive.tar.gz"
            sha = self.archive(path)
            output = io.StringIO()
            with redirect_stdout(output):
                main([str(path), "--verify"])
            self.assertEqual(output.getvalue(), f"Verified site archive {REVISION} sha256:{sha}\n")
            self.archive(path, revision="2" * 40)
            output = io.StringIO()
            with redirect_stdout(output), self.assertRaisesRegex(ValueError, "revision"):
                main([str(path), "--verify"])
            self.assertEqual(output.getvalue(), "")

    def test_receipt_requires_a_successful_promotion(self) -> None:
        main = runpy.run_path(str(PUBLISHER))["main"]
        config = {
            "access_key_id": "test",
            "secret_access_key": "test",
            "distribution_domain": "test.invalid",
            "release_store_arn": "test",
        }
        with TemporaryDirectory() as directory:
            path = Path(directory) / "promoted.tar.gz"
            sha = self.archive(path)
            for main_checks, fails, succeeds in (
                ([False], False, False),
                ([True, True], False, True),
                ([True, False], False, False),
                ([True, True], True, False),
            ):
                with self.subTest(main_checks=main_checks, fails=fails):
                    response = Mock(status=200)
                    response.headers.get_content_type.return_value = "text/html"
                    urlopen = MagicMock()
                    urlopen.return_value.__enter__.return_value = response
                    output = io.StringIO()
                    result = Mock(stdout='{"ETag":"test"}')
                    aws = Mock(
                        side_effect=[result, RuntimeError("promotion failed") if fails else result]
                    )
                    with (
                        patch.dict(
                            os.environ,
                            GITHUB_SHA=REVISION,
                            GITHUB_REF="refs/heads/main",
                            MODELWORKBENCH_SITE_PUBLISHER=json.dumps(config),
                        ),
                        patch.dict(
                            main.__globals__,
                            aws=aws,
                            upload=Mock(),
                            verify_markdown=Mock(),
                            still_main=Mock(side_effect=main_checks),
                        ),
                        patch("urllib.request.urlopen", urlopen),
                        redirect_stdout(output),
                    ):
                        if fails:
                            with self.assertRaisesRegex(RuntimeError, "promotion failed"):
                                main([str(path)])
                        else:
                            main([str(path)])
                    receipt = f"Published site archive {REVISION} sha256:{sha}"
                    self.assertEqual(receipt in output.getvalue(), succeeds)
                    self.assertEqual(
                        any(call.args[2] == "put-key" for call in aws.call_args_list),
                        main_checks[-1],
                    )

    def test_markdown_membership_is_stricter_than_manifest(self) -> None:
        verify = runpy.run_path(str(PUBLISHER))["verify_artifact"]
        with TemporaryDirectory() as directory:
            root = Path(directory)
            path = root / "archive"
            self.archive(path)
            with tarfile.open(path) as archive:
                archive.extractall(root, filter="data")
            path.unlink()
            page = root / "docs/new-lesson/index.html"
            page.parent.mkdir()
            page.write_text("<html>New lesson</html>")

            def reseal() -> None:
                files = {
                    p.relative_to(root).as_posix(): hashlib.sha256(p.read_bytes()).hexdigest()
                    for p in root.rglob("*")
                    if p.is_file() and p != root / "build.json"
                }
                (root / "build.json").write_text(json.dumps({"revision": REVISION, "files": files}))

            reseal()
            with self.assertRaisesRegex(ValueError, "inventory"):
                verify(root, REVISION)
            index = root / "llms.txt"
            entry = "- [New lesson](docs/new-lesson/index.md)\n"
            page.with_suffix(".md").write_text("# Lesson")
            index.write_text(index.read_text() + entry)
            reseal()
            verify(root, REVISION)
            guide = root / "workbench/index.md"
            guide.write_text("# Stale")
            reseal()
            with self.assertRaisesRegex(ValueError, "Workbench assets"):
                verify(root, REVISION)
            guide.write_text("# Page")
            index.write_text(index.read_text() + entry)
            reseal()
            with self.assertRaisesRegex(ValueError, "inventory"):
                verify(root, REVISION)

    def test_reject_wrong_type_stale_or_unavailable_markdown(self) -> None:
        probe = runpy.run_path(str(PUBLISHER))["verify_markdown"]
        files = {"docs/tutorial/index.md": hashlib.sha256(b"# Lesson").digest()}
        for status, mime, body in [
            (403, "text/markdown", b"# Lesson"),
            (200, "text/html", b"# Lesson"),
            (200, "text/markdown", b"# Old lesson"),
        ]:
            with (
                self.subTest(status=status, mime=mime, body=body),
                patch("urllib.request.urlopen") as opener,
            ):
                response = opener.return_value.__enter__.return_value
                response.status = status
                response.headers.get_content_type.return_value = mime
                response.read.return_value = body
                with self.assertRaisesRegex(RuntimeError, "Markdown response"):
                    probe("test.invalid", REVISION, files)
                opener.assert_called_once_with(
                    f"https://test.invalid/releases/{REVISION}/docs/tutorial/index.md", timeout=20
                )
