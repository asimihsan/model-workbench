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
        content = b"<html>Tested site</html>"
        manifest = json.dumps(
            {"revision": revision, "files": {"index.html": hashlib.sha256(content).hexdigest()}}
        ).encode()
        with tarfile.open(path, "w:gz") as archive:
            for name, data in (("index.html", content), ("build.json", manifest)):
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
