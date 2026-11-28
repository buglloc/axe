#!/usr/bin/env python3
"""Prepare and publish an OSS release from the local, trusted publisher checkout."""

import argparse
import base64
import hashlib
import json
import os
from datetime import datetime, timezone
from pathlib import Path
import re
import shutil
import subprocess
import stat
import sys
import tempfile
import tomllib
from urllib.parse import urlsplit, urlunsplit
from urllib.request import urlopen


ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
from bootstrap import generate as bootstrap_generate  # noqa: E402
from bootstrap.ascon import hexdigest as ascon_hexdigest  # noqa: E402


TARGETS = {
    "x86_64-linux": "x86_64-unknown-linux-musl",
    "aarch64-linux": "aarch64-unknown-linux-musl",
    "aarch64-darwin": "aarch64-apple-darwin",
}
# Bootstrap Store keys under b/: universal scripts and per-target Native loaders.
BOOTSTRAP_SCRIPTS = {"shell": "sh", "python": "py", "node": "js", "perl": "pl"}
BOOTSTRAP_NATIVE = {"x86_64-linux": ("x86_64", "amd64-linux"), "aarch64-linux": ("aarch64", "aarch64-linux")}
BINARIES = ("axe", "axe-relay", "vzik")

RELEASE_METADATA_PATHS = ("nix/axe-releases.json", "README.md", "web/content/changelog.md")


def asset_name(binary: str, target: str) -> str:
    return f"{binary}-{TARGETS[target]}"


def metadata_name(binary: str) -> str:
    return f"{binary}-releases.json"

VERSION = re.compile(r"\d+\.\d+\.\d+\Z")


class ReleaseError(Exception):
    pass


def run(*args: str, cwd: Path = ROOT, capture: bool = False, check: bool = True) -> str:
    result = subprocess.run(args, cwd=cwd, text=True, capture_output=capture, check=False)
    if check and result.returncode:
        raise ReleaseError(f"{' '.join(args)} failed ({result.returncode}): {result.stderr or ''}")
    return result.stdout.strip() if capture else ""


def git(*args: str) -> str:
    return run("git", *args, capture=True)


def git_status_paths(status: str) -> set[str]:
    return {line[2:].lstrip() for line in status.splitlines() if len(line) >= 3}


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def atomic_write(path: Path, data: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(mode="w", dir=path.parent, prefix=".release-", delete=False) as stream:
        temporary = Path(stream.name)
        try:
            stream.write(data)
            stream.flush()
            os.fsync(stream.fileno())
        except BaseException:
            temporary.unlink(missing_ok=True)
            raise
    try:
        os.chmod(temporary, stat.S_IMODE(path.stat().st_mode) if path.exists() else 0o644)
        temporary.replace(path)
    except BaseException:
        temporary.unlink(missing_ok=True)
        raise


def clean() -> None:
    if git("status", "--porcelain", "--untracked-files=normal"):
        raise ReleaseError("checkout is not clean; commit/review changes before publishing")
    if git("branch", "--show-current") != "main":
        raise ReleaseError("release requires the main branch")


def current_version() -> str:
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    if not VERSION.fullmatch(version):
        raise ReleaseError(f"expected numeric workspace SemVer, got {version}")
    return version


def last_tag() -> str | None:
    tags = git("tag", "--merged", "HEAD", "--list", "v[0-9]*")
    parsed = []
    for tag in tags.splitlines():
        if VERSION.fullmatch(tag[1:]):
            parsed.append((tuple(map(int, tag[1:].split("."))), tag))
    return max(parsed)[1] if parsed else None


def release_notes(page: Path) -> str:
    notes = page.read_text().strip() + "\n"
    if not notes.startswith("## "):
        raise ReleaseError("release notes must start with a Markdown section")
    return notes


def changelog_with_release(text: str, tag: str, date: str, notes: str) -> str:
    header = "+++\ntitle = \"Changelog\"\n+++\n"
    if not text.startswith(header):
        raise ReleaseError("invalid changelog frontmatter")
    body = text[len(header):].strip()

    entry = re.sub(r"(?m)^## ", "### ", notes.strip())
    existing = re.search(rf"(?m)^## \[{re.escape(tag)}\]\([^\n]+\) — [^\n]+$", body)
    if existing:
        following = body[existing.end():].split("\n## [", 1)[0].strip()
        if following != entry:
            raise ReleaseError(f"changelog entry differs from reviewed notes for {tag}")
        return text

    heading = f"## [{tag}](https://github.com/buglloc/axe/releases/tag/{tag}) — {date}"
    previous = "" if body == "No published releases yet." else body
    return header + "\n" + heading + "\n\n" + entry + "\n" + ("\n" + previous + "\n" if previous else "")


def page_for(version: str) -> Path:
    return ROOT / "release-notes" / f"v{version}.md"


def prepare(bump: str) -> None:
    clean()
    old = current_version()
    previous = last_tag()

    if previous is None:
        if bump != "initial":
            raise ReleaseError("first release requires 'initial' (uses the current workspace version)")
        version = old
    else:
        if bump == "initial":
            raise ReleaseError("only the first release accepts 'initial'")
        if old != previous[1:]:
            raise ReleaseError(f"Cargo version {old} does not match last tag {previous}")
        major, minor, patch = map(int, old.split("."))
        version = {"major": f"{major + 1}.0.0", "minor": f"{major}.{minor + 1}.0", "patch": f"{major}.{minor}.{patch + 1}"}[bump]

    tag = f"v{version}"
    if git("tag", "--list", tag):
        raise ReleaseError(f"tag {tag} already exists")
    page = page_for(version)
    if page.exists():
        raise ReleaseError(f"release notes already exist: {page}")

    source = f"{previous}..HEAD" if previous else "HEAD"
    history = git("log", "--format=%H%n%s%n%b%n---", source)
    if not history:
        raise ReleaseError("no commits since previous tag")
    changes = git("diff", "--stat", previous, "HEAD") if previous else git("log", "--stat", "--format=", "HEAD")
    paths = ("crates", "store", "config", "tools", "justfile", "flake.nix", "Cargo.toml", "web", "README.md", "BOOTSTRAP.md")
    patch = git("diff", "--no-ext-diff", previous, "HEAD", "--", *paths) if previous else ""
    if len(patch.encode()) > 150_000:
        patch = "Patch exceeds 150 KiB; no patch supplied. Do not infer behavior from filenames alone."

    context = (
        f"Release {tag}; source range: {previous or 'first release'}..HEAD\n\n"
        f"Commit messages:\n{history}\n\nChanged files:\n{changes}\n\n"
        f"Source diff:\n{patch}\n\n"
        f"Public project description:\n{(ROOT / 'README.md').read_text()[:25000]}\n"
    )
    prompt = (
        "Write English Markdown release notes for the OSS edition, using ONLY the attached "
        "source facts. Use ## Highlights, ## Changes and ## Fixes, in that order, and omit "
        "any section that has no supported entries. "
        "The README describes existing capabilities, not necessarily changes in this release: "
        "claim a new change only when supported by the commit range or source diff. "
        "Describe observable behavior, not guesses. End each claim with its commits as "
        "([abc1234](https://github.com/buglloc/axe/commit/<full hash>)), comma-separated. "
        "Do not include a heading for the version, preamble, code fence, or invented links. "
        "Never mention the evidence, its sources or its limits; leave out what it does not support. "
        "Output ONLY the Markdown body; a human will review before publication. Use skill://avoid-ai-writing"
    )

    with tempfile.TemporaryDirectory(prefix=".axe-release-", dir=ROOT) as temporary:
        evidence = Path(temporary) / "evidence.txt"
        evidence.write_text(context)
        notes = run("omp",  "--no-extensions", "--max-time", "10m", "-p", f"@{evidence}", prompt, capture=True)
    if not notes.startswith("## ") or "```" in notes:
        raise ReleaseError("OMP did not return reviewable Markdown notes")

    manifest = ROOT / "Cargo.toml"
    lock = ROOT / "Cargo.lock"
    original_manifest = manifest.read_text()
    original_lock = lock.read_bytes()
    prefix, separator, section = original_manifest.partition("[workspace.package]\n")
    updated, count = re.subn(r'(?m)^version = "[^"\n]+"$', f'version = "{version}"', section, count=1)
    if not separator or count != 1:
        raise ReleaseError("cannot locate workspace version")

    try:
        atomic_write(manifest, prefix + separator + updated)
        run("cargo", "update", "--workspace")
        page.parent.mkdir(parents=True, exist_ok=True)
        atomic_write(page, notes.rstrip() + "\n")
    except BaseException:
        manifest.write_text(original_manifest)
        lock.write_bytes(original_lock)
        page.unlink(missing_ok=True)
        raise

    print(f"Prepared {tag}; review {page}, Cargo.toml, Cargo.lock, then commit and push main.")


def release_cli(
    edition: Path,
    stage: Path,
    phase: str,
    directory: Path | None,
    *,
    binaries: tuple[str, ...] = BINARIES,
    targets: tuple[str, ...] = tuple(TARGETS),
) -> None:
    producer = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve() / "debug" / "axe-store"
    for binary in binaries:
        command = [
            str(producer),
            "--config",
            str(edition / "config" / "store.json"),
            "release",
            "--binary",
            binary,
            "--input",
            str(stage),
            "--metadata",
            str(stage / metadata_name(binary)),
            f"--{phase}-only",
        ]
        for target in targets:
            command.extend(("--target", target))
        if directory is not None:
            command.extend(("--backend", "directory", "--directory", str(directory)))
        run(*command, cwd=edition)


def release_records(stage: Path) -> dict:
    records = {binary: json.loads((stage / metadata_name(binary)).read_text()) for binary in BINARIES}
    if any(set(items) != set(TARGETS) for items in records.values()):
        raise ReleaseError("release metadata does not contain all binaries and targets")
    return records


def verify_public_objects(stage: Path, *, stable: bool = False) -> None:
    for binary, items in release_records(stage).items():
        for target, record in items.items():
            name = asset_name(binary, target)
            expected = sha256(stage / name)
            url = record["stable_url"] if stable else record["url"]
            if not url.startswith("https://"):
                raise ReleaseError(f"release URL is not HTTPS: {name}")
            digest = hashlib.sha256()

            with urlopen(url, timeout=60) as response:
                if response.status != 200 or response.geturl() != url:
                    raise ReleaseError(f"release object unreadable at expected URL: {url}")
                remaining = (stage / name).stat().st_size
                while remaining:
                    block = response.read(min(1024 * 1024, remaining))
                    if not block:
                        raise ReleaseError(f"truncated release object: {name}")
                    digest.update(block)
                    remaining -= len(block)
                if response.read(1):
                    raise ReleaseError(f"oversized release object: {name}")

            if digest.hexdigest() != expected:
                raise ReleaseError(f"public release object differs from staged asset: {name}")


def verify_native_http_object(stage: Path) -> None:
    """Every bootstrap falls back to plain HTTP: it must serve the payload
    directly, without a redirect to HTTPS."""

    bundle = json.loads((stage / "bootstrap-manifest.json").read_text())["bundle"]
    for target, manifest in bundle["targets"].items():
        url = f"http://{manifest['host']}:{manifest['ports']['http']}{manifest['path']}"
        payload = stage / asset_name("axe", target)
        digest = hashlib.sha256()
        with urlopen(url, timeout=60) as response:
            if response.status != 200 or response.geturl() != url:
                raise ReleaseError(
                    f"Native bootstrap HTTP object redirected or unreadable: {url}"
                )
            remaining = payload.stat().st_size
            while remaining:
                block = response.read(min(1024 * 1024, remaining))
                if not block:
                    raise ReleaseError(f"truncated Native bootstrap HTTP payload: {url}")
                digest.update(block)
                remaining -= len(block)
            if response.read(1):
                raise ReleaseError(f"oversized Native bootstrap HTTP payload: {url}")
        if digest.hexdigest() != sha256(payload):
            raise ReleaseError(f"Native bootstrap HTTP payload differs from staged axe: {url}")


def render_downloads(readme: str, tag: str, records: dict, assets: dict) -> str:
    if set(records) != set(BINARIES) or any(set(items) != set(TARGETS) for items in records.values()):
        raise ReleaseError("cannot update README from incomplete release metadata")
    github = f"https://github.com/buglloc/axe/releases/download/{tag}"

    lines = [
        "## Downloads",
        "",
        f"Release [{tag}](https://github.com/buglloc/axe/releases/tag/{tag}). Verify the binary's SHA-256 before installation; [SHA256SUMS]({github}/SHA256SUMS) lists every asset.",
        "",
        "| Target | Binary | SHA-256 |",
        "| --- | --- | --- |",
    ]

    for binary in BINARIES:
        for target in TARGETS:
            name = asset_name(binary, target)
            record = records[binary][target]
            if (
                record["version"] != tag[1:]
                or not record["url"].startswith("https://")
                or not record["url"].endswith(f"/releases/{tag}/{target}/{binary}")
                or not record["stable_url"].endswith(f"/stable/{target}/{binary}")
            ):
                raise ReleaseError(f"unexpected release URL or version for {name}")
            digest = base64.b64decode(record["hash"].removeprefix("sha256-"), validate=True).hex()
            if record["hash"] != "sha256-" + base64.b64encode(bytes.fromhex(assets[name])).decode() or digest != assets[name]:
                raise ReleaseError(f"metadata hash does not match GitHub asset: {name}")
            lines.append(f"| {binary} {target} | [GitHub]({github}/{name}) · [S3]({record['url']}) | `{digest}` |")
    section = "\n".join(lines) + "\n\n"

    marker = "## Downloads\n"
    if readme.count(marker) != 1:
        raise ReleaseError("README must contain exactly one Downloads section")
    start = readme.index(marker)
    end = readme.find("\n## ", start + len(marker))
    if end < 0:
        raise ReleaseError("README Downloads section must end at the next heading")
    return readme[:start] + section + readme[end + 1:]


def gh_release(tag: str) -> dict | None:
    result = subprocess.run(("gh", "release", "view", tag, "--json", "isDraft,body,assets"), cwd=ROOT, capture_output=True, text=True, check=False)

    if result.returncode == 0:
        return json.loads(result.stdout)
    if "release not found" in result.stderr.lower() or "http 404" in result.stderr.lower():
        return None
    raise ReleaseError(f"cannot inspect GitHub release {tag}: {result.stderr}")


def remote_tag(tag: str) -> str | None:
    output = git("ls-remote", "--tags", "origin", f"refs/tags/{tag}", f"refs/tags/{tag}^{{}}")
    refs = dict(line.split("\t", 1)[::-1] for line in output.splitlines())

    if not refs:
        return None
    return refs.get(f"refs/tags/{tag}^{{}}") or refs.get(f"refs/tags/{tag}")


def metadata_commit_parent(stage: Path) -> str | None:
    parent = git("rev-parse", "-q", "--verify", "HEAD^")
    if not parent:
        return None
    changed = set(git("diff-tree", "--no-commit-id", "--name-only", "-r", "HEAD").splitlines())
    if not changed or not changed.issubset(RELEASE_METADATA_PATHS):
        return None
    dirty = git("status", "--porcelain", "--untracked-files=normal")
    if dirty:
        paths = git_status_paths(dirty)
        if paths - set(RELEASE_METADATA_PATHS):
            return None
        raise ReleaseError("local metadata commit has uncommitted metadata changes; resolve them before retrying")
    manifest = stage / "manifest.json"
    if not manifest.is_file() or json.loads(manifest.read_text())["commit"] != parent:
        raise ReleaseError("local metadata commit does not belong to the staged release")
    return parent


def resume_metadata_push(stage: Path) -> bool:
    parent = metadata_commit_parent(stage)
    if parent is None:
        return False
    if git("branch", "--show-current") != "main":
        raise ReleaseError("metadata retry requires the main branch")
    commit = git("rev-parse", "HEAD")
    remote = git("ls-remote", "origin", "refs/heads/main")
    remote_commit = remote.split()[0] if remote else None
    if remote_commit == commit:
        return True
    if remote_commit != parent:
        raise ReleaseError("origin/main moved after the metadata commit; resolve it before retrying")
    verify_remote_source(parent)
    run("git", "push", "origin", "main")
    return True


def commit_release_metadata(version: str) -> bool:
    dirty = git("status", "--porcelain", "--untracked-files=normal")
    paths = git_status_paths(dirty)
    unexpected = paths - set(RELEASE_METADATA_PATHS)
    if unexpected:
        raise ReleaseError(f"unexpected changes after publication: {', '.join(sorted(unexpected))}")
    run("git", "add", "--", *RELEASE_METADATA_PATHS)
    staged = git("diff", "--cached", "--name-only", "--", *RELEASE_METADATA_PATHS)
    if not staged:
        return False
    run("git", "commit", "-m", f"Update release metadata for v{version}")
    run("git", "push", "origin", "main")
    return True


def verify_remote_source(commit: str) -> None:
    remote = git("ls-remote", "origin", "refs/heads/main")
    if not remote or remote.split()[0] != commit:
        raise ReleaseError("push the reviewed release commit to origin/main first")

    if run("gh", "repo", "view", "--json", "nameWithOwner", "--jq", ".nameWithOwner", capture=True) != "buglloc/axe":
        raise ReleaseError("GitHub CLI is not targeting the public buglloc/axe repository")


BOOTSTRAP_FILES = ("bootstrap.json", "bootstrap-manifest.json")


def bootstrap_asset_names() -> set[str]:
    return set(BOOTSTRAP_FILES)


def read_bootstrap_config(edition: Path) -> list[str]:
    """Return the edition's default bootstrap arguments; generate.py validates them."""

    path = edition / "config" / "bootstrap.json"
    if not path.is_file():
        return []

    value = json.loads(path.read_text())
    if not isinstance(value, dict) or set(value) - {"default_args"}:
        raise ReleaseError(f"{path} may contain only default_args")
    return value.get("default_args", [])


def store_url(config: dict, key: str, scheme: str = "https") -> str:
    storage = config["storage"]
    endpoint = urlsplit(storage["endpoint"])
    path = f"/{storage['bucket'].strip('/')}/{storage['release_prefix'].strip('/')}/{key.lstrip('/')}"
    return urlunsplit((scheme, endpoint.netloc, path, "", ""))


def bootstrap_bundle(version: str, out: Path, config: dict, default_args: list[str]) -> dict:
    """Describe the released axe payloads for bootstrap/generate.py."""

    endpoint = urlsplit(config["storage"]["endpoint"])
    if endpoint.scheme != "https" or not endpoint.hostname:
        raise ReleaseError("bootstrap release requires an HTTPS Store endpoint")

    targets = {}
    for target in BOOTSTRAP_NATIVE:
        payload = (out / asset_name("axe", target)).read_bytes()
        targets[target] = {
            "host": endpoint.hostname,
            "path": urlsplit(store_url(config, f"releases/v{version}/{target}/axe")).path,
            "ports": {"https": endpoint.port or 443, "http": 80},
            "addresses": list(config["consumer"]["addresses"]),
            "size": len(payload),
            "sha256": hashlib.sha256(payload).hexdigest(),
            # Pure Python and slow (~1 min per target): compute once.
            "ascon_hash256": ascon_hexdigest(payload),
        }

    try:
        return bootstrap_generate.validate(
            {"version": version, "default_args": default_args, "targets": targets}
        )
    except bootstrap_generate.BundleError as error:
        raise ReleaseError(f"invalid bootstrap configuration: {error}") from error


def _size_metadata(size: int) -> dict:
    return {"size": size, "base64_size": (size + 2) // 3 * 4, "hex_size": size * 2}


def stage_bootstrap(version: str, stage: Path, config: dict, default_args: list[str]) -> None:
    """Build every bootstrap asset from the axe payloads in *stage* into
    stage/.bootstrap-assets, and write bootstrap.json (website) and
    bootstrap-manifest.json (publisher)."""

    bundle = bootstrap_bundle(version, stage, config, default_args)
    assets = stage / ".bootstrap-assets"
    work = stage / ".bootstrap-work"
    assets.mkdir()
    work.mkdir()

    for name, data in bootstrap_generate.render_scripts(bundle).items():
        (assets / name).write_bytes(data)
    for target, (arch, name) in BOOTSTRAP_NATIVE.items():
        header = work / f"{target}.h"
        header.write_text(bootstrap_generate.native_header(bundle, target), encoding="ascii")
        run(str(ROOT / "bootstrap/native/build.sh"), arch, str(header), str(assets / name))

    records = {}
    for path in sorted(assets.iterdir()):
        immutable_key = f"releases/v{version}/b/{path.name}"
        stable_key = f"b/{path.name}"
        records[path.name] = {
            "immutable_key": immutable_key,
            "stable_key": stable_key,
            "url": store_url(config, immutable_key),
            "stable_url": store_url(config, stable_key),
            "http_url": store_url(config, immutable_key, "http"),
            "stable_http_url": store_url(config, stable_key, "http"),
            "sha256": sha256(path),
            "size": path.stat().st_size,
        }

    def script(runtime: str, label: str) -> dict:
        name = BOOTSTRAP_SCRIPTS[runtime]
        return {
            "label": label,
            "content_base64": base64.b64encode((assets / name).read_bytes()).decode("ascii"),
            "url": records[name]["stable_url"],
            "http_url": records[name]["stable_http_url"],
            **_size_metadata(records[name]["size"]),
        }

    scripts = {
        "shell": script("shell", "POSIX shell bootstrap"),
        "python": script("python", "Python bootstrap"),
        "node": script("node", "Node.js bootstrap"),
        "perl": script("perl", "Perl bootstrap"),
    }
    document = {"version": version, "default_args": bundle["default_args"], "targets": {}}
    for target, (_, name) in BOOTSTRAP_NATIVE.items():
        native = {
            "label": "native ELF",
            "content_base64": base64.b64encode((assets / name).read_bytes()).decode("ascii"),
            "download_url": records[name]["url"],
            "stable_url": records[name]["stable_url"],
            "stable_http_url": records[name]["stable_http_url"],
            **_size_metadata(records[name]["size"]),
        }
        payload = {key: bundle["targets"][target][key] for key in ("size", "sha256")}
        document["targets"][target] = {**payload, "runtimes": {**scripts, "native": native}}

    atomic_write(stage / "bootstrap.json", json.dumps(document, sort_keys=True, indent=2) + "\n")
    atomic_write(
        stage / "bootstrap-manifest.json",
        json.dumps({"version": version, "assets": records, "bundle": bundle}, sort_keys=True, indent=2) + "\n",
    )
    shutil.rmtree(work)


def bootstrap_asset_records(stage: Path) -> dict[str, dict]:
    document = json.loads((stage / "bootstrap-manifest.json").read_text())
    return document["assets"]


def release_asset_cli(
    edition: Path,
    stage: Path,
    phase: str,
    directory: Path | None,
) -> None:
    producer = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve() / "debug" / "axe-store"
    for name, record in bootstrap_asset_records(stage).items():
        command = [
            str(producer),
            "--config",
            str(edition / "config" / "store.json"),
            "release-asset",
            "--input",
            str(stage / ".bootstrap-assets" / name),
            "--immutable-key",
            record["immutable_key"],
            "--stable-key",
            record["stable_key"],
            f"--{phase}-only",
        ]
        if directory is not None:
            command.extend(("--backend", "directory", "--directory", str(directory)))
        run(*command, cwd=edition)


def verify_bootstrap_assets(stage: Path, *, stable: bool = False) -> None:
    for name, record in bootstrap_asset_records(stage).items():
        source = stage / ".bootstrap-assets" / name
        expected = sha256(source)
        if expected != record["sha256"] or source.stat().st_size != record["size"]:
            raise ReleaseError(f"staged bootstrap asset changed: {name}")
        url = record["stable_url"] if stable else record["url"]
        if not url.startswith("https://"):
            raise ReleaseError(f"bootstrap asset URL is not HTTPS: {url}")
        digest = hashlib.sha256()
        with urlopen(url, timeout=60) as response:
            if response.status != 200 or response.geturl() != url:
                raise ReleaseError(f"bootstrap asset unreadable at expected URL: {url}")
            remaining = record["size"]
            while remaining:
                block = response.read(min(1024 * 1024, remaining))
                if not block:
                    raise ReleaseError(f"truncated bootstrap asset: {name}")
                digest.update(block)
                remaining -= len(block)
            if response.read(1):
                raise ReleaseError(f"oversized bootstrap asset: {name}")
        if digest.hexdigest() != expected:
            raise ReleaseError(f"bootstrap asset differs from staged asset: {name}")

def stage_assets(version: str, commit: str, out: Path, edition: Path, page: Path) -> Path:
    stage = out / "releases" / f"v{version}"
    index = edition / "store" / "bootstrap-index.cbor.zst"
    if not index.is_file():
        raise ReleaseError(f"signed Store bootstrap snapshot missing: {index}")
    snapshot = sha256(index)
    notes = release_notes(page)
    manifest_path = stage / "manifest.json"

    if manifest_path.exists():
        manifest = json.loads(manifest_path.read_text())
        if (
            manifest["commit"] != commit
            or manifest["version"] != version
            or manifest["snapshot"] != snapshot
            or manifest["notes"] != hashlib.sha256(notes.encode()).hexdigest()
        ):
            raise ReleaseError("staged release inputs changed; do not reuse or move an existing tag")
        if sha256(stage / "notes.md") != manifest["notes"]:
            raise ReleaseError("staged release notes differ from reviewed notes")
        expected_assets = (
            {asset_name(binary, target) for binary in BINARIES for target in TARGETS}
            | bootstrap_asset_names()
        )
        if not expected_assets.issubset(manifest["assets"]):
            raise ReleaseError("staged release does not contain every binary and bootstrap asset")
        for name, digest in manifest["assets"].items():
            if sha256(stage / name) != digest:
                raise ReleaseError(f"staged release asset changed: {name}")
        for name, record in bootstrap_asset_records(stage).items():
            if sha256(stage / ".bootstrap-assets" / name) != record["sha256"]:
                raise ReleaseError(f"staged bootstrap asset changed: {name}")
        return stage
    if stage.exists():
        raise ReleaseError(f"incomplete release staging directory: {stage}; inspect before retry")

    checks = (
        ("cargo", "fmt", "--all", "--", "--check"),
        ("just", "check"),
        ("cargo", "clippy", "--locked", "--workspace", "--all-targets", "--all-features", "--", "-D", "warnings"),
        ("just", "smoke"),
        ("just", "build-all"),
        ("just", "build-relay-all"),
        ("just", "build-vzik-all"),
        ("cargo", "build", "--locked", "-p", "axe-store"),
    )
    for command in checks:
        run(*command)

    if sha256(index) != snapshot:
        raise ReleaseError("Store bootstrap changed during build")
    native = out / asset_name("axe", "x86_64-linux")
    output = run(str(native), "--version", capture=True)
    if f"axe {version}+{commit[:12]} (edition oss;" not in output:
        raise ReleaseError(f"built binary has wrong version, source commit or edition: {output}")

    config = json.loads((edition / "config" / "store.json").read_text())
    default_args = read_bootstrap_config(edition)

    stage.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".release-stage-", dir=stage.parent) as temporary:
        pending = Path(temporary)

        assets: dict[str, str] = {}
        for name in (asset_name(binary, target) for binary in BINARIES for target in TARGETS):
            source = out / name
            if not source.is_file():
                raise ReleaseError(f"missing built asset: {source}")
            shutil.copy2(source, pending / name)
            assets[name] = sha256(pending / name)

        stage_bootstrap(version, pending, config, default_args)
        for name in BOOTSTRAP_FILES:
            assets[name] = sha256(pending / name)

        run("just", "_web-inventory", str(pending / asset_name("axe", "x86_64-linux")), str(pending / "registry.json"))
        assets["registry.json"] = sha256(pending / "registry.json")

        checksums = dict(assets)
        checksums.update(
            {f"b/{name}": record["sha256"] for name, record in bootstrap_asset_records(pending).items()}
        )
        atomic_write(pending / "notes.md", notes)
        atomic_write(
            pending / "SHA256SUMS",
            "".join(f"{digest}  {name}\n" for name, digest in sorted(checksums.items())),
        )
        assets["SHA256SUMS"] = sha256(pending / "SHA256SUMS")
        atomic_write(
            pending / "manifest.json",
            json.dumps(
                {
                    "version": version,
                    "commit": commit,
                    "edition": "oss",
                    "snapshot": snapshot,
                    "notes": hashlib.sha256(notes.encode()).hexdigest(),
                    "assets": assets,
                },
                indent=2,
            )
            + "\n",
        )
        pending.rename(stage)
    return stage


def publish(version: str, out: Path, edition: Path, directory: Path | None) -> None:
    if edition != ROOT or json.loads((edition / "config/edition.json").read_text())["id"] != "oss":
        raise ReleaseError("public GitHub releases require the OSS edition root")
    tag = f"v{version}"

    page = page_for(version)
    if not page.is_file() or current_version() != version:
        raise ReleaseError(f"commit version {version} and reviewed notes {page} first")
    commit = git("rev-parse", "HEAD")
    stage = out / "releases" / tag
    if directory is None and resume_metadata_push(stage):
        print(f"Published {tag}; metadata commit already pushed")
        return

    dirty = git("status", "--porcelain", "--untracked-files=normal")
    if dirty:
        allowed = set(RELEASE_METADATA_PATHS) | {str(page.relative_to(ROOT))}
        if not stage.joinpath("manifest.json").exists() or git_status_paths(dirty) - allowed:
            raise ReleaseError("checkout has changes unrelated to this staged release")

        metadata = stage / "axe-releases.json"
        if metadata.exists() and (edition / "nix" / "axe-releases.json").read_text() != metadata.read_text():
            raise ReleaseError("release metadata changed independently of staged publication")
    if not stage.joinpath("manifest.json").exists():
        clean()
    if directory is None:
        verify_remote_source(commit)

    local_tag = git("rev-parse", "-q", "--verify", f"refs/tags/{tag}^{{}}") if git("tag", "--list", tag) else None
    if local_tag is not None and local_tag != commit:
        raise ReleaseError(f"existing tag {tag} points to another commit")
    if directory is None:
        remote = remote_tag(tag)
        if remote is not None and remote != commit:
            raise ReleaseError(f"remote tag {tag} points to another commit")
        if remote is not None and local_tag is None:
            raise ReleaseError(f"fetch the existing remote tag {tag} before retrying")

    if not stage.joinpath("manifest.json").exists() and (
        local_tag is not None or (directory is None and remote is not None)
    ):
        raise ReleaseError(f"tag {tag} already exists; restore the original dist/releases/{tag} before retrying")

    stage = stage_assets(version, commit, out, edition, page)
    if directory is not None:
        release_cli(edition, stage, "immutable", directory)
        release_asset_cli(edition, stage, "immutable", directory)
        release_cli(edition, stage, "stable", directory)
        release_asset_cli(edition, stage, "stable", directory)
        print(f"Verified local directory release {tag} at {directory}; no tag, GitHub, or S3 changes")
        return

    if local_tag is None:
        run("git", "tag", "-a", tag, "-m", f"AXE {tag}")
    if remote_tag(tag) is None:
        run("git", "push", "origin", f"refs/tags/{tag}")

    release = gh_release(tag)
    if release is None:
        run("gh", "release", "create", tag, "--verify-tag", "--draft", "--title", tag, "--notes-file", str(stage / "notes.md"))
        release = gh_release(tag)
    if release is None or release["body"].strip() != (stage / "notes.md").read_text().strip():
        raise ReleaseError("GitHub release body differs from reviewed notes")

    release_cli(edition, stage, "immutable", None)
    release_asset_cli(edition, stage, "immutable", None)
    records = release_records(stage)
    assets = json.loads((stage / "manifest.json").read_text())["assets"]
    baseline = subprocess.run(("git", "show", "HEAD:README.md"), cwd=ROOT, check=True, capture_output=True, text=True).stdout
    readme = render_downloads(baseline, tag, records, assets)
    if dirty and "README.md" in git_status_paths(dirty) and (ROOT / "README.md").read_text() != readme:
        raise ReleaseError("README changes are not the expected staged download table")
    verify_public_objects(stage)
    verify_bootstrap_assets(stage)
    verify_native_http_object(stage)

    expected = json.loads((stage / "manifest.json").read_text())["assets"]
    for name, digest in expected.items():
        if name not in {asset["name"] for asset in release["assets"]}:
            run("gh", "release", "upload", tag, str(stage / name))
        with tempfile.TemporaryDirectory(prefix="axe-gh-asset-") as temporary:
            run("gh", "release", "download", tag, "--pattern", name, "--dir", temporary)
            if sha256(Path(temporary) / name) != digest:
                raise ReleaseError(f"GitHub release asset differs from staged binary: {name}")

    if release["isDraft"]:
        run("gh", "release", "edit", tag, "--draft=false")
    release_cli(edition, stage, "stable", None)
    release_asset_cli(edition, stage, "stable", None)
    verify_public_objects(stage, stable=True)
    verify_bootstrap_assets(stage, stable=True)

    data = (stage / "axe-releases.json").read_text()
    records = release_records(stage)
    if any(item["version"] != version for items in records.values() for item in items.values()):
        raise ReleaseError("release metadata has mismatched versions")

    atomic_write(edition / "nix" / "axe-releases.json", data)
    changelog = ROOT / "web" / "content" / "changelog.md"
    atomic_write(changelog, changelog_with_release(changelog.read_text(), tag, datetime.now(timezone.utc).date().isoformat(), release_notes(page)))
    atomic_write(ROOT / "README.md", readme)
    committed = commit_release_metadata(version)
    if committed:
        print(f"Published {tag}; metadata committed and pushed to main")
    else:
        print(f"Published {tag}; metadata was already committed")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    subcommands = parser.add_subparsers(dest="command", required=True)
    prepare_parser = subcommands.add_parser("prepare")
    prepare_parser.add_argument("bump", choices=("initial", "major", "minor", "patch"))
    publish_parser = subcommands.add_parser("publish")
    publish_parser.add_argument("--edition-root", type=Path, default=ROOT)
    publish_parser.add_argument("--output", type=Path, default=ROOT / "dist")

    publish_parser.add_argument("--local-directory", type=Path, help="exercise complete local publication without GitHub, S3, or tags")
    arguments = parser.parse_args()

    if arguments.command == "prepare":
        prepare(arguments.bump)
    else:
        publish(current_version(), arguments.output.resolve(), arguments.edition_root.resolve(), arguments.local_directory.resolve() if arguments.local_directory else None)


if __name__ == "__main__":
    try:
        main()
    except (ReleaseError, OSError, subprocess.CalledProcessError) as error:
        print(f"release: {error}", file=sys.stderr)
        sys.exit(1)
