"""Build the updater manifest (latest.json) for a release from the signed update bundles.

    python scripts/make-latest-json.py <dir with bundles and .sig files> <tag> <notes.md> [--out-dir <dir>] [--require-platforms <list>] > latest.json

Jenzo's in-app updater reads it from releases/latest/download/latest.json.
"""

from __future__ import annotations

import argparse
import datetime
import json
import os
import pathlib
import re
import sys

# platform key -> file-name suffix of its update bundle
PLATFORMS = {
    "windows-x86_64": "_x64-setup.exe",
    "darwin-aarch64": "_aarch64.app.tar.gz",
    "darwin-x86_64": "_x64.app.tar.gz",
    "linux-x86_64": "_amd64.AppImage",
}

BUNDLE_PREFIXES = (
    "Jenzo Download Manager",
    "Jenzo.Download.Manager",
    "Jenzo",
)

WHATS_NEW_HEADING_RE = re.compile(
    r"^##\s+what['\u2019]s\s+new(?:\b[^\r\n]*)?(?:\r?\n|$)",
    re.IGNORECASE | re.MULTILINE,
)
NEXT_H2_RE = re.compile(r"^##\s+", re.MULTILINE)


class ManifestError(Exception):
    """Raised when update bundle discovery or validation fails."""


def normalize_asset_name(filename: str) -> str:
    """Normalize asset filenames consistently with release.yml (`tr " " "."`)."""
    return filename.replace(" ", ".")


def extract_release_notes(notes_text: str) -> str:
    """Extract the 'What's New' section case-insensitively (straight or curly apostrophe)."""
    match = WHATS_NEW_HEADING_RE.search(notes_text)
    if not match:
        return ""
    rest = notes_text[match.end() :]
    next_heading = NEXT_H2_RE.search(rest)
    if next_heading:
        rest = rest[: next_heading.start()]
    return rest.strip()


def _bundle_pattern(suffix: str) -> re.Pattern[str]:
    prefix_pat = "|".join(re.escape(p) for p in BUNDLE_PREFIXES)
    return re.compile(rf"^(?:{prefix_pat})_([^_]+){re.escape(suffix)}$")


def _find_signature(bundle: pathlib.Path, normalized_name: str, out_dir: pathlib.Path | None) -> pathlib.Path | None:
    candidates = [
        bundle.with_name(bundle.name + ".sig"),
        bundle.with_name(normalized_name + ".sig"),
    ]
    if out_dir is not None:
        candidates.append(out_dir / f"{normalized_name}.sig")
    return next((c for c in candidates if c.is_file()), None)


def parse_required_platforms(raw: str | None) -> list[str]:
    if raw is None:
        return []
    platforms = [p.strip() for p in raw.split(",") if p.strip()]
    if not platforms:
        raise ManifestError("--require-platforms must specify at least one platform")
    unknown = [p for p in platforms if p not in PLATFORMS]
    if unknown:
        raise ManifestError(f"Unknown platform(s) in --require-platforms: {', '.join(unknown)}")
    return platforms


def build_manifest(
    src: pathlib.Path,
    tag: str,
    notes_path: pathlib.Path,
    *,
    out_dir: pathlib.Path | None = None,
    require_platforms: list[str] | None = None,
    base_url: str | None = None,
) -> dict[str, object]:
    if not src.is_dir():
        raise ManifestError(f"Source directory does not exist: {src}")
    if out_dir is not None and not out_dir.is_dir():
        raise ManifestError(f"Output directory does not exist: {out_dir}")

    version = tag.lstrip("v")
    if not version:
        raise ManifestError(f"Invalid tag: {tag!r}")

    base = base_url or os.environ.get("UPDATE_BASE_URL") or f"https://github.com/Jenzo0/jenzo-download-manager/releases/download/{tag}/"
    if not base.endswith("/"):
        base += "/"

    platforms: dict[str, dict[str, str]] = {}
    for key, suffix in PLATFORMS.items():
        pattern = _bundle_pattern(suffix)
        candidates = sorted(
            (p for p in src.rglob(f"*{suffix}") if p.is_file() and pattern.match(p.name)),
            key=lambda p: str(p),
        )
        for cand in candidates:
            match = pattern.match(cand.name)
            assert match is not None
            bundle_version = match.group(1)
            if bundle_version != version:
                # The app would report another version than the manifest and be offered it forever.
                raise ManifestError(
                    f"{cand.name} doesn't match tag {tag}: bump the version in tauri.conf.json, Cargo.toml and app/package.json"
                )

        if not candidates:
            print(f"warning: no signed bundle for {key}", file=sys.stderr)
            continue

        selected: tuple[pathlib.Path, str, str] | None = None
        for cand in candidates:
            normalized_name = normalize_asset_name(cand.name)
            sig = _find_signature(cand, normalized_name, out_dir)
            if sig is not None:
                sig_text = sig.read_text(encoding="utf-8").strip()
                if sig_text:
                    selected = (cand, normalized_name, sig_text)
                    break

        if selected is None:
            print(f"warning: no signed bundle for {key}", file=sys.stderr)
            continue

        _, normalized_name, sig_text = selected
        if " " in normalized_name or any(ch.isspace() for ch in normalized_name):
            raise ManifestError(f"Normalized asset filename still contains whitespace: {normalized_name!r}")

        if out_dir is not None:
            expected_asset = out_dir / normalized_name
            if not expected_asset.is_file():
                raise ManifestError(f"Expected asset missing from --out-dir ({out_dir}): {normalized_name}")

        platforms[key] = {"signature": sig_text, "url": base + normalized_name}

    if require_platforms:
        missing = [p for p in require_platforms if p not in platforms]
        if missing:
            raise ManifestError(f"Missing signed update bundle(s) for required platform(s): {', '.join(missing)}")

    if not platforms:
        raise ManifestError("no signed update bundles found")

    notes_text = notes_path.read_text(encoding="utf-8")
    return {
        "version": version,
        "notes": extract_release_notes(notes_text),
        "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "platforms": platforms,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Build Tauri updater latest.json manifest.")
    parser.add_argument("src", type=pathlib.Path, help="Directory with update bundles and .sig files")
    parser.add_argument("tag", help="Release tag (e.g. v1.0.2)")
    parser.add_argument("notes", type=pathlib.Path, help="Path to RELEASE_NOTES.md")
    parser.add_argument("--out-dir", type=pathlib.Path, default=None, help="Directory containing staged release assets")
    parser.add_argument(
        "--require-platforms",
        default=None,
        help="Comma-separated list of required platform keys (e.g. windows-x86_64,darwin-aarch64,darwin-x86_64,linux-x86_64)",
    )
    args = parser.parse_args(argv)

    try:
        required = parse_required_platforms(args.require_platforms)
        manifest = build_manifest(
            args.src,
            args.tag,
            args.notes,
            out_dir=args.out_dir,
            require_platforms=required,
        )
    except ManifestError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1

    json.dump(manifest, sys.stdout, indent=2)
    sys.stdout.write("\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
