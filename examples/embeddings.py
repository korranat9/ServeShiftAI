"""Single-device, local-only multilingual E5 example for managed profiles."""
import argparse
import asyncio
import base64
import os

os.environ["HF_HUB_OFFLINE"] = "1"
import torch
from aiohttp import web
from transformers import AutoModel, AutoTokenizer


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--weights", required=True)
    args = parser.parse_args()
    torch.set_num_threads(2)
    tokenizer = AutoTokenizer.from_pretrained(args.weights, local_files_only=True)
    model = AutoModel.from_pretrained(
        args.weights, local_files_only=True, use_safetensors=True
    ).eval().cuda()
    lock = asyncio.Lock()

    @torch.inference_mode()
    def encode(texts, fmt):
        batch = tokenizer(texts, padding=True, truncation=True,
                          max_length=512, return_tensors="pt").to("cuda")
        mask = batch["attention_mask"].unsqueeze(-1)
        pooled = (model(**batch).last_hidden_state * mask).sum(1) / mask.sum(1)
        vectors = torch.nn.functional.normalize(pooled, dim=1).cpu()
        data = []
        for i, vector in enumerate(vectors):
            value = (vector.tolist() if fmt == "float" else
                     base64.b64encode(vector.numpy().astype("<f4").tobytes()).decode())
            data.append({"object": "embedding", "index": i, "embedding": value})
        tokens = int(mask.sum())
        return {"object": "list", "model": "multilingual-e5-small", "data": data,
                "usage": {"prompt_tokens": tokens, "total_tokens": tokens}}

    async def embeddings(request):
        obj = await request.json()
        texts = obj.get("input")
        if isinstance(texts, str):
            texts = [texts]
        fmt = obj.get("encoding_format", "float")
        if (not isinstance(texts, list) or not 1 <= len(texts) <= 16
                or not all(isinstance(t, str) and 0 < len(t) <= 8192 for t in texts)
                or fmt not in ("float", "base64") or obj.get("dimensions", 384) != 384):
            return web.json_response({"error": {"message": "Expected 1-16 strings and 384 dimensions"}}, status=400)
        async with lock:
            return web.json_response(await asyncio.to_thread(encode, texts, fmt))

    async def health(_):
        return web.json_response({"ok": True})

    app = web.Application()
    app.router.add_get("/health", health)
    app.router.add_post("/v1/embeddings", embeddings)
    web.run_app(app, host="127.0.0.1", port=args.port, access_log=None)


if __name__ == "__main__":
    main()
