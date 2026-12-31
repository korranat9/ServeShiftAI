"""Install as custom_nodes/serveshift_tts/__init__.py in the dedicated ComfyUI tree."""
import json
from functools import lru_cache
from pathlib import Path

import folder_paths
import numpy as np
import onnxruntime as ort
import torch
from fastthaig2p import G2P, ipa_to_kokoro

ROOT = Path(folder_paths.models_dir) / "makham"
RATE = 24000


@lru_cache(maxsize=1)
def load():
    settings = ort.SessionOptions()
    settings.intra_op_num_threads = 2
    session = ort.InferenceSession(str(ROOT / "kokoro_thai.onnx"), settings,
                                   providers=["CPUExecutionProvider"])
    return session, G2P(), json.loads((ROOT / "config.json").read_text())["vocab"]


class Narration:
    @classmethod
    def INPUT_TYPES(cls):
        return {"required": {
            "text": ("STRING", {"multiline": True, "default": ""}),
            "voice": (["female", "male"],),
            "frames": ("INT", {"min": 17, "max": 121, "default": 81}),
        }}

    RETURN_TYPES = ("AUDIO",)
    FUNCTION = "speak"
    CATEGORY = "audio"

    def speak(self, text, voice, frames):
        if voice not in ("male", "female") or not 17 <= frames <= 121 or len(text) > 120:
            raise ValueError("Invalid narration")
        track = np.zeros(frames * RATE // 24, dtype=np.float32)
        if text.strip():
            session, g2p, vocab = load()
            phones = ipa_to_kokoro(g2p.convert(text.strip()))
            ids = [vocab[c] for c in phones if c in vocab]
            if not 1 <= len(ids) < 510:
                raise ValueError("Use a short Thai sentence")
            styles = np.load(ROOT / f"newvoice_{voice}.npy", allow_pickle=False)
            wave = session.run(None, {
                "input_ids": np.array([[0, *ids, 0]], dtype=np.int64),
                "ref_s": styles[len(ids)].reshape(1, 256).astype(np.float32),
                "speed": np.array([1.0], dtype=np.float32),
            })[0].reshape(-1)
            if len(wave) > len(track):
                raise ValueError("Shorten narration or increase the frame count")
            offset = (len(track) - len(wave)) // 2
            track[offset:offset + len(wave)] = wave
        return ({"waveform": torch.from_numpy(track).view(1, 1, -1), "sample_rate": RATE},)


NODE_CLASS_MAPPINGS = {"ServeShiftNarration": Narration}
