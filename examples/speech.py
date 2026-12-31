"""Standalone local-only MakHamTTS Thai speech server for managed profiles."""
import argparse
import asyncio
import io
import json
import os
from pathlib import Path

os.environ["HF_HUB_OFFLINE"] = "1"
import numpy as np
import onnxruntime as ort
import soundfile as sf
from aiohttp import web
from fastthaig2p import G2P, ipa_to_kokoro

RATE = 24000


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--weights", type=Path, required=True)
    parser.add_argument("--threads", type=int, default=2)
    args = parser.parse_args()

    opts = ort.SessionOptions()
    opts.intra_op_num_threads = max(1, args.threads)
    session = ort.InferenceSession(
        str(args.weights / "kokoro_thai.onnx"),
        opts,
        providers=["CPUExecutionProvider"],
    )
    vocab = json.loads((args.weights / "config.json").read_text())["vocab"]
    voices = {
        name: np.load(args.weights / f"newvoice_{name}.npy", allow_pickle=False)
        for name in ("female", "male")
    }
    g2p = G2P()
    lock = asyncio.Lock()

    def synthesize(text, voice, fmt, speed):
        phones = ipa_to_kokoro(g2p.convert(text))
        ids = [vocab[c] for c in phones if c in vocab]
        if not 1 <= len(ids) < 510:
            raise ValueError("Input produced an unsupported phoneme length")
        styles = voices[voice]
        wave = session.run(
            None,
            {
                "input_ids": np.array([[0, *ids, 0]], dtype=np.int64),
                "ref_s": styles[len(ids)].reshape(1, 256).astype(np.float32),
                "speed": np.array([speed], dtype=np.float32),
            },
        )[0].reshape(-1)
        clipped = np.clip(wave, -1.0, 1.0)
        if fmt == "pcm":
            pcm = (clipped * 32767.0).astype("<i2").tobytes()
            return pcm, "audio/pcm"
        buf = io.BytesIO()
        sf.write(buf, clipped, RATE, format="WAV", subtype="PCM_16")
        return buf.getvalue(), "audio/wav"

    async def speech(request):
        try:
            obj = await request.json()
        except Exception:
            return web.json_response({"error": {"message": "Invalid JSON"}}, status=400)
        if not isinstance(obj, dict):
            return web.json_response({"error": {"message": "Expected a JSON object"}}, status=400)
        text = obj.get("input")
        voice = obj.get("voice", "female")
        fmt = obj.get("response_format", "wav")
        speed = obj.get("speed", 1.0)
        if (
            not isinstance(text, str)
            or not 0 < len(text.strip()) <= 500
            or not isinstance(voice, str) or voice not in voices
            or fmt not in ("wav", "pcm")
            or not isinstance(speed, (int, float))
            or isinstance(speed, bool)
            or not 0.5 <= float(speed) <= 2.0
        ):
            return web.json_response(
                {"error": {"message": "Expected Thai input (1-500 chars), voice female/male, format wav/pcm and speed 0.5-2.0"}},
                status=400,
            )
        async with lock:
            try:
                data, mime = await asyncio.to_thread(
                    synthesize, text.strip(), voice, fmt, float(speed)
                )
            except ValueError as err:
                return web.json_response({"error": {"message": str(err)}}, status=400)
        return web.Response(body=data, content_type=mime)

    async def health(_):
        return web.json_response({"ok": True})

    app = web.Application()
    app.router.add_get("/health", health)
    app.router.add_post("/v1/audio/speech", speech)
    web.run_app(app, host="127.0.0.1", port=args.port, access_log=None)


if __name__ == "__main__":
    main()
