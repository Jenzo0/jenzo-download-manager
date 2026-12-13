"""Unit tests for scripts/make-latest-json.py."""

from __future__ import annotations

import importlib.util
import json
import pathlib
import subprocess
import sys
import tempfile
import unittest

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent
SCRIPT_PATH = REPO_ROOT / "scripts" / "make-latest-json.py"
RELEASE_NOTES_PATH = REPO_ROOT / "docs" / "RELEASE_NOTES.md"

_SPEC = importlib.util.spec_from_file_location("make_latest_json", SCRIPT_PATH)
assert _SPEC is not None and _SPEC.loader is not None
_MODULE = importlib.util.module_from_spec(_SPEC)
_SPEC.loader.exec_module(_MODULE)


class MakeLatestJsonTests(unittest.TestCase):
    def _create_signed_bundle(self, directory: pathlib.Path, filename: str, signature: str) -> None:
        directory.mkdir(parents=True, exist_ok=True)
        (directory / filename).write_bytes(b"bundle-payload")
        (directory / f"{filename}.sig").write_text(signature, encoding="utf-8")

    def _stage_out_dir(self, src: pathlib.Path, out: pathlib.Path) -> None:
        out.mkdir(parents=True, exist_ok=True)
        for p in src.rglob("*"):
            if p.is_file():
                (out / p.name.replace(" ", ".")).write_bytes(p.read_bytes())

    def _run_cli(self, *args: str) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            [sys.executable, str(SCRIPT_PATH), *args],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            encoding="utf-8",
            check=False,
        )

    def test_generates_manifest_for_all_four_platforms_with_normalized_urls(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            artifacts = root / "artifacts"
            out = root / "out"

            bundles = {
                "windows-x86_64": ("jenzo-windows-x64", "Jenzo Download Manager_1.0.2_x64-setup.exe", "sig-win-x64"),
                "linux-x86_64": ("jenzo-linux-x64", "Jenzo Download Manager_1.0.2_amd64.AppImage", "sig-linux-x64"),
                "darwin-aarch64": ("jenzo-macos-arm64", "Jenzo_1.0.2_aarch64.app.tar.gz", "sig-mac-arm64"),
                "darwin-x86_64": ("jenzo-macos-x64", "Jenzo_1.0.2_x64.app.tar.gz", "sig-mac-x64"),
            }
            for subdir, filename, sig in bundles.values():
                self._create_signed_bundle(artifacts / subdir, filename, sig)
            self._stage_out_dir(artifacts, out)

            res = self._run_cli(
                str(out),
                "v1.0.2",
                str(RELEASE_NOTES_PATH),
                "--out-dir",
                str(out),
                "--require-platforms",
                "windows-x86_64,darwin-aarch64,darwin-x86_64,linux-x86_64",
            )
            self.assertEqual(res.returncode, 0, res.stderr)

            manifest = json.loads(res.stdout)
            self.assertEqual(manifest["version"], "1.0.2")
            self.assertTrue(manifest["notes"].strip())
            expected_notes = _MODULE.extract_release_notes(RELEASE_NOTES_PATH.read_text(encoding="utf-8"))
            self.assertEqual(manifest["notes"], expected_notes)
            self.assertNotIn("Verify Checksums", manifest["notes"])

            out_files = {p.name for p in out.iterdir() if p.is_file()}
            self.assertEqual(set(manifest["platforms"].keys()), set(bundles.keys()))
            for platform, (_, raw_name, expected_sig) in bundles.items():
                entry = manifest["platforms"][platform]
                self.assertEqual(entry["signature"], expected_sig)
                self.assertNotIn(" ", entry["url"])
                expected_asset = raw_name.replace(" ", ".")
                self.assertTrue(entry["url"].endswith(f"/releases/download/v1.0.2/{expected_asset}"))
                self.assertIn(expected_asset, out_files)

    def test_discovers_all_prefixes_from_unnormalized_artifacts_against_normalized_out_dir(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            artifacts = root / "artifacts"
            out = root / "out"

            self._create_signed_bundle(artifacts, "Jenzo Download Manager_1.0.2_x64-setup.exe", "sig-win")
            self._create_signed_bundle(artifacts, "Jenzo.Download.Manager_1.0.2_amd64.AppImage", "sig-lin")
            self._create_signed_bundle(artifacts, "Jenzo_1.0.2_aarch64.app.tar.gz", "sig-arm")
            self._create_signed_bundle(artifacts, "Jenzo Download Manager_1.0.2_x64.app.tar.gz", "sig-mac")
            self._stage_out_dir(artifacts, out)

            res = self._run_cli(
                str(artifacts),
                "v1.0.2",
                str(RELEASE_NOTES_PATH),
                "--out-dir",
                str(out),
                "--require-platforms",
                "windows-x86_64,darwin-aarch64,darwin-x86_64,linux-x86_64",
            )
            self.assertEqual(res.returncode, 0, res.stderr)
            manifest = json.loads(res.stdout)
            for entry in manifest["platforms"].values():
                self.assertNotIn(" ", entry["url"])
                asset = entry["url"].rsplit("/", 1)[-1]
                self.assertTrue((out / asset).is_file())

    def test_fails_when_required_platform_is_missing_or_unsigned(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            artifacts = root / "artifacts"
            out = root / "out"

            self._create_signed_bundle(artifacts, "Jenzo Download Manager_1.0.2_x64-setup.exe", "sig-win")
            self._create_signed_bundle(artifacts, "Jenzo_1.0.2_aarch64.app.tar.gz", "sig-arm")
            self._create_signed_bundle(artifacts, "Jenzo_1.0.2_x64.app.tar.gz", "sig-mac")
            # Linux bundle exists, but its .sig is missing.
            (artifacts / "Jenzo Download Manager_1.0.2_amd64.AppImage").write_bytes(b"linux-bundle")
            self._stage_out_dir(artifacts, out)

            res = self._run_cli(
                str(out),
                "v1.0.2",
                str(RELEASE_NOTES_PATH),
                "--out-dir",
                str(out),
                "--require-platforms",
                "windows-x86_64,darwin-aarch64,darwin-x86_64,linux-x86_64",
            )
            self.assertNotEqual(res.returncode, 0)
            self.assertIn("linux-x86_64", res.stderr)

    def test_fails_when_expected_asset_is_missing_from_out_dir(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            artifacts = root / "artifacts"
            out = root / "out"
            out.mkdir()

            self._create_signed_bundle(artifacts, "Jenzo Download Manager_1.0.2_x64-setup.exe", "sig-win")
            # Intentionally do NOT copy the Windows bundle into out/.

            res = self._run_cli(
                str(artifacts),
                "v1.0.2",
                str(RELEASE_NOTES_PATH),
                "--out-dir",
                str(out),
                "--require-platforms",
                "windows-x86_64",
            )
            self.assertNotEqual(res.returncode, 0)
            self.assertIn("Jenzo.Download.Manager_1.0.2_x64-setup.exe", res.stderr)

    def test_fails_on_bundle_version_mismatch(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            artifacts = root / "artifacts"
            self._create_signed_bundle(artifacts, "Jenzo Download Manager_1.0.1_x64-setup.exe", "sig-win")

            res = self._run_cli(
                str(artifacts),
                "v1.0.2",
                str(RELEASE_NOTES_PATH),
                "--require-platforms",
                "windows-x86_64",
            )
            self.assertNotEqual(res.returncode, 0)
            self.assertIn("doesn't match tag v1.0.2", res.stderr)

    def test_extracts_whats_new_case_insensitively_with_straight_or_curly_apostrophe(self) -> None:
        cases = [
            "## What's new\n\n- Lowercase heading\n\n## Checksums\nignored",
            "## What's New in v1.0.2\n\n- Versioned heading\n\n## Footer",
            "## what\u2019s NEW\r\n\r\n- Curly apostrophe\r\n\r\n## Next\r\nignored",
        ]
        for text in cases:
            extracted = _MODULE.extract_release_notes(text)
            self.assertTrue(extracted)
            self.assertNotIn("ignored", extracted)
            self.assertNotIn("Footer", extracted)


if __name__ == "__main__":
    unittest.main()
