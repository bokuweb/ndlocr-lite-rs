"""固定資産の取得と破損拒否をネットワークなしで検証する。"""
import hashlib
import io
from urllib.error import HTTPError, URLError
import importlib.util
import tempfile
import json
from unittest.mock import call, patch
import unittest
from pathlib import Path


class FetchAssetsTests(unittest.TestCase):
    def setUp(self):
        spec = importlib.util.spec_from_file_location("fetch", Path(__file__).resolve().parents[1] / "tools/fetch_upstream_assets.py")
        self.fetch = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.fetch)

    def test_verified_asset_and_offline_revalidation(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "source"
            source.write_bytes(b"model")
            asset = {"name": "model.onnx", "url": source.as_uri(), "sha256": hashlib.sha256(b"model").hexdigest()}
            target = root / "out"
            self.fetch.fetch_asset(asset, target)
            source.unlink()
            self.fetch.fetch_asset(asset, target, offline=True)
            (target / "model.onnx").write_bytes(b"broken")
            with self.assertRaises(ValueError):
                self.fetch.fetch_asset(asset, target, offline=True)

    def test_v2_fetch_and_offline_use_the_pinned_manifest(self):
        root = Path(__file__).resolve().parents[1]
        manifest = json.loads((root / "docs/upstream-assets-v2.json").read_text())
        self.assertEqual(manifest["revision"], "1f3adc7af311af1ce4cbbd4d9089f30781d01313")
        names = {asset["name"] for asset in manifest["assets"]}
        self.assertTrue({
            "deim-s-1024x1024-261124.onnx",
            "parseq-ndl-24x256-30-tiny-499epoch-261124.onnx",
            "parseq-ndl-24x384-50-tiny-278epoch-261124.onnx",
            "parseq-ndl-24x768-100-tiny-153epoch-261124.onnx",
            "NDLmoji.yaml",
            "LICENCE",
            "LICENCE_DEPENDENCEIES",
        } <= names)
        with patch("sys.argv", ["fetch", "models", "--version", "v2", "--offline"]):
            with patch.object(self.fetch, "fetch_asset") as fetch_asset:
                self.fetch.main()
            self.assertEqual(
                [call.args for call in fetch_asset.call_args_list],
                [(asset, Path("models"), True) for asset in manifest["assets"]],
            )

    @patch("time.sleep")
    @patch("urllib.request.urlopen")
    def test_service_unavailable_retries_then_verifies(self, open_url, sleep):
        url = "https://example.org/model"
        asset = {"name": "model.onnx", "url": url, "sha256": hashlib.sha256(b"model").hexdigest()}
        for data in (b"model", b"bad"):
            with self.subTest(data=data), tempfile.TemporaryDirectory() as directory:
                open_url.reset_mock()
                sleep.reset_mock()
                busy = HTTPError(url, 503, "busy", {}, io.BytesIO())
                open_url.side_effect = [busy, io.BytesIO(data)]
                target = Path(directory) / asset["name"]
                if data == b"model":
                    self.fetch.fetch_asset(asset, directory)
                    self.assertEqual(target.read_bytes(), data)
                else:
                    with self.assertRaisesRegex(ValueError, "checksum mismatch"):
                        self.fetch.fetch_asset(asset, directory)
                    self.assertFalse(target.exists())
                self.assertTrue(busy.closed)
                self.assertEqual(open_url.call_args_list, [call(url, timeout=60)] * 2)
                sleep.assert_called_once_with(2)

    @patch("time.sleep")
    @patch("urllib.request.urlopen")
    def test_retry_limit_and_permanent_failure_keep_existing_file(self, open_url, sleep):
        url = "https://example.org/model"
        asset = {"name": "model.onnx", "url": url, "sha256": "0" * 64}
        for code, delays in [(503, [2, 4]), (404, [])]:
            with self.subTest(code=code), tempfile.TemporaryDirectory() as directory:
                target = Path(directory) / asset["name"]
                target.write_bytes(b"existing")
                open_url.reset_mock()
                sleep.reset_mock()
                errors = [HTTPError(url, code, "error", {}, None) for _ in range(len(delays) + 1)]
                open_url.side_effect = errors
                with self.assertRaises(HTTPError) as caught:
                    self.fetch.fetch_asset(asset, directory)
                self.assertIs(caught.exception, errors[-1])
                self.assertEqual(sleep.call_args_list, [call(n) for n in delays])
                self.assertEqual(target.read_bytes(), b"existing")

    @patch("time.sleep")
    @patch("urllib.request.urlopen")
    def test_open_timeouts_share_the_service_unavailable_retry_budget(self, open_url, sleep):
        url = "https://example.org/model"
        asset = {"name": "model.onnx", "url": url, "sha256": hashlib.sha256(b"model").hexdigest()}
        with tempfile.TemporaryDirectory() as directory:
            target = Path(directory) / asset["name"]
            target.write_bytes(b"existing")
            last = TimeoutError("read timed out")
            open_url.side_effect = [HTTPError(url, 503, "busy", {}, None), TimeoutError(), last]
            with self.assertRaises(TimeoutError) as caught:
                self.fetch.fetch_asset(asset, directory)
            self.assertIs(caught.exception, last)
            self.assertEqual(sleep.call_args_list, [call(2), call(4)])
            self.assertEqual(target.read_bytes(), b"existing")

            sleep.reset_mock()
            open_url.side_effect = [URLError("unknown host")]
            with self.assertRaises(URLError):
                self.fetch.fetch_asset(asset, directory)
            sleep.assert_not_called()

            open_url.side_effect = [TimeoutError(), URLError(TimeoutError()), io.BytesIO(b"model")]
            self.fetch.fetch_asset(asset, directory)
            self.assertEqual(sleep.call_args_list, [call(2), call(4)])
            self.assertEqual(target.read_bytes(), b"model")

    def test_bad_download_preserves_existing_file(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "source"
            source.write_bytes(b"bad")
            output = root / "out"
            output.mkdir()
            (output / "model.onnx").write_bytes(b"existing")
            asset = {"name": "model.onnx", "url": source.as_uri(), "sha256": "0" * 64}
            with self.assertRaises(ValueError):
                self.fetch.fetch_asset(asset, output)
            self.assertEqual((output / "model.onnx").read_bytes(), b"existing")
            self.assertEqual(list(output.iterdir()), [output / "model.onnx"])


if __name__ == "__main__":
    unittest.main()
