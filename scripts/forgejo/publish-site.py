"""Publish the browser-tested Model Workbench site from a protected main run."""

import base64
import concurrent.futures
import hashlib
import json
import mimetypes
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import urllib.request
from collections.abc import Mapping
from pathlib import Path
from typing import TypedDict

BUCKET = "modelworkbench-site-519160639284"
MIME_TYPES = {
    ".md": "text/markdown; charset=utf-8",
    ".txt": "text/plain; charset=utf-8",
    ".css": "text/css",
    ".html": "text/html",
    ".js": "text/javascript",
    ".json": "application/json",
    ".svg": "image/svg+xml",
    ".wasm": "application/wasm",
    ".woff2": "font/woff2",
}


class PublisherConfiguration(TypedDict):
    access_key_id: str
    secret_access_key: str
    distribution_domain: str
    release_store_arn: str


def aws(
    environment: Mapping[str, str],
    service: str,
    command: str,
    *args: str,
    check: bool = True,
) -> subprocess.CompletedProcess[str]:
    region = "us-east-2" if service == "s3api" else "us-east-1"
    result = subprocess.run(
        ["aws", "--region", region, "--no-cli-pager", "--output", "json", service, command, *args],
        env=environment,
        capture_output=True,
        text=True,
        check=False,
    )
    if check and result.returncode:
        raise RuntimeError(f"{service} {command} failed: {result.stderr.strip()}")
    return result


def digest(path: Path) -> bytes:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").digest()


def upload(
    environment: Mapping[str, str], root: Path, revision: str, relative: str, sha256: bytes
) -> None:
    path = root / relative
    checksum = base64.b64encode(sha256).decode("ascii")
    content_type = MIME_TYPES.get(path.suffix) or mimetypes.guess_type(path.name)[0]
    content_type = content_type or "application/octet-stream"
    address = ("--bucket", BUCKET, "--key", f"releases/{revision}/{relative}")
    result = aws(
        environment,
        "s3api",
        "put-object",
        *address,
        "--body",
        str(path),
        "--if-none-match",
        "*",
        "--checksum-sha256",
        checksum,
        "--content-type",
        content_type,
        "--cache-control",
        "public, max-age=0, must-revalidate",
        check=False,
    )
    if result.returncode and "PreconditionFailed" not in result.stderr:
        raise RuntimeError(f"S3 upload failed for {relative}: {result.stderr.strip()}")
    remote = json.loads(
        aws(
            environment,
            "s3api",
            "head-object",
            *address,
            "--checksum-mode",
            "ENABLED",
        ).stdout
    )
    if remote.get("ChecksumSHA256") != checksum or remote["ContentType"] != content_type:
        raise RuntimeError(f"S3 verification failed for {relative}")


def still_main(revision: str) -> bool:
    request = urllib.request.Request(
        f"{os.environ['GITHUB_API_URL']}/repos/{os.environ['GITHUB_REPOSITORY']}/branches/main",
        headers={"Authorization": "token " + os.environ["FORGEJO_TOKEN"]},
    )
    with urllib.request.urlopen(request, timeout=15) as response:
        commit = json.load(response)["commit"]
    head = commit.get("id") or commit.get("sha")
    return isinstance(head, str) and head == revision


def verify_artifact(root: Path, revision: str) -> dict[str, bytes]:
    manifest_path = root / "build.json"
    manifest = json.loads(manifest_path.read_text())
    files = {
        path.relative_to(root).as_posix(): digest(path)
        for path in root.rglob("*")
        if path.is_file()
    }
    expected = {path: checksum.hex() for path, checksum in files.items() if path != "build.json"}
    if manifest["revision"] != revision or manifest["files"] != expected:
        raise ValueError("Artifact does not match its revision and file manifest")
    browser = json.loads((root / "workbench/build.json").read_text())
    assets = {
        name.removeprefix("workbench/"): checksum
        for name, checksum in expected.items()
        if name.startswith("workbench/") and name != "workbench/build.json"
    }
    if browser["revision"] != revision or browser["artifacts_sha256"] != assets:
        raise ValueError("Workbench assets differ from the site revision or manifest")
    expected_pages = {
        path.removesuffix(".html") + ".md"
        for path in files
        if (
            path in {"index.html", "workbench/index.html"}
            or (path.startswith("docs/") and path.endswith("/index.html"))
        )
        and path not in {"docs/search/index.html", "docs/genindex/index.html"}
    } | {"semantics.md"}
    if not {"llms.txt", "docs/index.md", "workbench/index.md", "index.md"} <= files.keys():
        raise ValueError("Missing site Markdown")
    index = (root / "llms.txt").read_text()
    entries = re.findall(r"^- \[.+?\]\(([^)]+)\)$", index, re.MULTILINE)
    if (
        not index.startswith("# Model Workbench\n")
        or len(entries) != len(expected_pages)
        or set(entries) != expected_pages
        or not expected_pages <= files.keys()
    ):
        raise ValueError("Incomplete or duplicate llms.txt inventory")
    return files


def verify_markdown(host: str, revision: str, files: dict[str, bytes]) -> None:
    def probe(name: str) -> None:
        url = f"https://{host}/releases/{revision}/{name}"
        with urllib.request.urlopen(url, timeout=20) as response:
            mime = "text/plain" if name == "llms.txt" else "text/markdown"
            if (
                response.status != 200
                or response.headers.get_content_type() != mime
                or hashlib.sha256(response.read()).digest() != files[name]
            ):
                raise RuntimeError(f"Markdown response does not match the release at {url}")

    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        list(
            pool.map(
                probe,
                (
                    name
                    for name in files
                    if name in {"llms.txt", "semantics.md", "index.md"}
                    or name.endswith("/index.md")
                ),
            )
        )


def publish(root: Path, revision: str, configuration: PublisherConfiguration) -> bool:
    if os.environ["GITHUB_REF"] != "refs/heads/main" or not re.fullmatch("[0-9a-f]{40}", revision):
        raise ValueError("Publishing requires a full revision from main")
    if not still_main(revision):
        print(f"Skipping superseded main revision {revision}")
        return False

    files = verify_artifact(root, revision)
    environment = os.environ.copy()
    for name in ("FORGEJO_TOKEN", "AWS_SESSION_TOKEN", "AWS_SECURITY_TOKEN", "AWS_PROFILE"):
        environment.pop(name, None)
    environment["AWS_ACCESS_KEY_ID"] = configuration["access_key_id"]
    environment["AWS_SECRET_ACCESS_KEY"] = configuration["secret_access_key"]
    store = ("--kvs-arn", configuration["release_store_arn"])
    current = json.loads(
        aws(environment, "cloudfront-keyvaluestore", "describe-key-value-store", *store).stdout
    )
    with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
        list(pool.map(lambda pair: upload(environment, root, revision, *pair), files.items()))

    host = configuration["distribution_domain"]
    verify_markdown(host, revision, files)
    for relative in ("", "docs/", "workbench/"):
        url = f"https://{host}/releases/{revision}/{relative}"
        with urllib.request.urlopen(url, timeout=20) as response:
            if response.status != 200 or response.headers.get_content_type() != "text/html":
                raise RuntimeError(f"Unexpected response from {url}")

    if not still_main(revision):
        print(f"Skipping promotion of superseded main revision {revision}")
        return False
    aws(
        environment,
        "cloudfront-keyvaluestore",
        "put-key",
        *store,
        "--if-match",
        current["ETag"],
        "--key",
        "current",
        "--value",
        revision,
    )
    print(f"Promoted {revision} on {host}")
    return True


def main(arguments: list[str]) -> None:
    if not arguments or arguments[1:] not in ([], ["--verify"]):
        sys.exit("usage: publish-site.py ARCHIVE [--verify]")
    revision = os.environ["GITHUB_SHA"]
    with tempfile.TemporaryDirectory() as directory, tempfile.TemporaryFile() as snapshot:
        root = Path(directory)
        with Path(arguments[0]).open("rb") as stream:
            shutil.copyfileobj(stream, snapshot)
        snapshot.seek(0)
        archive_sha256 = hashlib.file_digest(snapshot, "sha256").hexdigest()
        snapshot.seek(0)
        with tarfile.open(fileobj=snapshot, mode="r:gz") as archive:
            archive.extractall(root, filter="data")
        if arguments[1:]:
            verify_artifact(root, revision)
            print(f"Verified site archive {revision} sha256:{archive_sha256}")
        else:
            config: PublisherConfiguration = json.loads(
                os.environ.pop("MODELWORKBENCH_SITE_PUBLISHER")
            )
            if publish(root, revision, config):
                print(f"Published site archive {revision} sha256:{archive_sha256}")


if __name__ == "__main__":
    main(sys.argv[1:])
