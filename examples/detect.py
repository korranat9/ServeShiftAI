"""Standalone local-only RT-DETR object detection server for managed profiles."""
import argparse
import asyncio
import base64
import io
import os
from pathlib import Path

os.environ["HF_HUB_OFFLINE"] = "1"
import torch
from aiohttp import web
from PIL import Image
from transformers import AutoImageProcessor, AutoModelForObjectDetection

Image.MAX_IMAGE_PIXELS = 16_000_000
ALLOWED_PREFIXES = (
    "data:image/png;base64,",
    "data:image/jpeg;base64,",
    "data:image/jpg;base64,",
    "data:image/webp;base64,",
)


def decode_image(uri):
    if not isinstance(uri, str) or not uri.startswith(ALLOWED_PREFIXES):
        raise ValueError("Expected a base64 PNG, JPEG or WebP data URI")
    _, payload = uri.split(";base64,", 1)
    raw = base64.b64decode(payload, validate=True)
    if len(raw) > 6 * 1024 * 1024:
        raise ValueError("Decoded image exceeds 6 MiB")
    expected = uri.split("/", 1)[1].split(";", 1)[0].upper()
    if expected == "JPG":
        expected = "JPEG"
    with Image.open(io.BytesIO(raw), formats=[expected]) as img:
        if img.width * img.height > Image.MAX_IMAGE_PIXELS:
            raise ValueError("Image exceeds 16 megapixels")
        img.load()
        return img.convert("RGB")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--weights", type=Path, required=True)
    parser.add_argument("--device", default="cuda")
    args = parser.parse_args()

    torch.set_num_threads(2)
    device = args.device if (args.device == "cpu" or torch.cuda.is_available()) else "cpu"
    processor = AutoImageProcessor.from_pretrained(args.weights, local_files_only=True)
    model = (
        AutoModelForObjectDetection.from_pretrained(
            args.weights, local_files_only=True, use_safetensors=True
        )
        .eval()
        .to(device)
    )
    id2label = model.config.id2label
    lock = asyncio.Lock()

    @torch.inference_mode()
    def detect(image, threshold, max_detections, allowed_labels):
        width, height = image.size
        inputs = processor(images=image, return_tensors="pt").to(device)
        outputs = model(**inputs)
        target_sizes = torch.tensor([[height, width]], device=device)
        result = processor.post_process_object_detection(
            outputs, threshold=threshold, target_sizes=target_sizes
        )[0]
        items = []
        for score, label_id, box in zip(
            result["scores"].cpu().tolist(),
            result["labels"].cpu().tolist(),
            result["boxes"].cpu().tolist(),
        ):
            name = id2label.get(int(label_id), str(label_id))
            if allowed_labels is not None and name not in allowed_labels:
                continue
            items.append(
                {
                    "label": name,
                    "confidence": round(float(score), 4),
                    "box": {
                        "x1": round(float(box[0]), 2),
                        "y1": round(float(box[1]), 2),
                        "x2": round(float(box[2]), 2),
                        "y2": round(float(box[3]), 2),
                    },
                }
            )
        items.sort(key=lambda x: x["confidence"], reverse=True)
        return {
            "object": "list",
            "model": "rtdetr-r18vd",
            "image": {"width": width, "height": height},
            "data": items[:max_detections],
        }

    async def detections(request):
        try:
            obj = await request.json()
        except Exception:
            return web.json_response({"error": {"message": "Invalid JSON"}}, status=400)
        if not isinstance(obj, dict):
            return web.json_response({"error": {"message": "Expected a JSON object"}}, status=400)
        threshold = obj.get("threshold", 0.5)
        max_det = obj.get("max_detections", 50)
        labels = obj.get("labels")
        if (
            not isinstance(threshold, (int, float))
            or isinstance(threshold, bool)
            or not 0.0 <= float(threshold) <= 1.0
            or not isinstance(max_det, int)
            or isinstance(max_det, bool)
            or not 1 <= max_det <= 500
            or (
                labels is not None
                and (
                    not isinstance(labels, list)
                    or not all(isinstance(x, str) and x.strip() for x in labels)
                )
            )
        ):
            return web.json_response(
                {"error": {"message": "Invalid detection parameters"}}, status=400
            )
        allowed = set(labels) if labels is not None else None
        async with lock:
            try:
                image = await asyncio.to_thread(decode_image, obj.get("image"))
            except (OSError, ValueError, Image.DecompressionBombError):
                return web.json_response({"error": {"message": "Invalid or oversized image"}}, status=400)
            result = await asyncio.to_thread(
                detect, image, float(threshold), max_det, allowed
            )
        return web.json_response(result)

    async def health(_):
        return web.json_response({"ok": True})

    app = web.Application(client_max_size=8 * 1024 * 1024)
    app.router.add_get("/health", health)
    app.router.add_post("/v1/detections", detections)
    web.run_app(app, host="127.0.0.1", port=args.port, access_log=None)


if __name__ == "__main__":
    main()
