"""Check static ComfyUI weight references without importing or executing nodes."""
import argparse
import json
from pathlib import Path
import sys

FOLDERS = {
    "unet_name": ("diffusion_models", "unet"),
    "clip_name": ("text_encoders", "clip"),
    "vae_name": ("vae",),
    "ckpt_name": ("checkpoints",),
    "lora_name": ("loras",),
    "control_net_name": ("controlnet",),
    "clip_vision_name": ("clip_vision",),
    "upscale_model": ("upscale_models",),
}


def inventory(data, root):
    root = root.resolve(strict=True)
    if not isinstance(data, dict) or not data:
        raise ValueError("Expected a non-empty API graph or workflow manifest")
    if all(isinstance(v, dict) and "class_type" in v for v in data.values()):
        data = {"graph": {"graph": data}}
    results = []
    for service, spec in data.items():
        graph = spec.get("graph") if isinstance(spec, dict) else None
        if not isinstance(graph, dict) or not graph:
            raise ValueError("Export ComfyUI in API format")
        for node_id, node in graph.items():
            if not isinstance(node, dict) or not isinstance(node.get("inputs"), dict):
                raise ValueError("Expected API node inputs")
            found = False
            kind = node.get("class_type", "")
            for field, value in node["inputs"].items():
                key = "clip_name" if field in ("clip_name1", "clip_name2", "clip_name3") else field
                if kind == "UpscaleModelLoader" and key == "model_name":
                    key = "upscale_model"
                if key not in FOLDERS:
                    continue
                found = True
                ref = dict(service=service, node=node_id, field=field)
                if not isinstance(value, str):
                    results.append(dict(ref, status="dynamic"))
                    continue
                name = value.replace(chr(92), "/")
                if ":" in name or any(p in ("", ".", "..") for p in name.split("/")):
                    raise ValueError("Unsafe model path")
                status = "missing"
                for folder in FOLDERS[key]:
                    path = (root / folder / name).resolve()
                    path.relative_to(root)
                    if path.is_file() and path.stat().st_size:
                        status = "present"
                        break
                results.append(dict(ref, file=name, status=status))
            if not found and "loader" in kind.lower():
                results.append(dict(service=service, node=node_id, loader=kind, status="review"))
    return results


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("workflow", type=Path)
    parser.add_argument("models", type=Path)
    args = parser.parse_args()
    try:
        rows = inventory(json.loads(args.workflow.read_text()), args.models)
    except (OSError, ValueError) as exc:
        parser.error(str(exc))
    print(json.dumps(rows, indent=2))
    sys.exit(0 if rows and all(row["status"] == "present" for row in rows) else 1)
