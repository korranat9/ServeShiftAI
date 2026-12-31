// wanGraph is bundled from the same reviewed template as the gateway.
"use strict";
let videoSession, renderTimer, mediaUrl;
function videoOperations(id) {
  const base = "/comfy/" + id;
  return [
    {
      method: "POST",
      path: base + "/prompt",
      studio: true,
      input: {
        summary: "ComfyUI · Submit the approved workflow",
        body: { prompt: wanGraph },
      },
    },
    {
      method: "GET",
      path: base + "/workflow",
      input: { summary: "Get the approved ComfyUI graph and bounds" },
    },
    {
      method: "GET",
      path: base + "/queue",
      input: { summary: "Show active render IDs, backlog and archive usage" },
    },
    {
      method: "GET",
      path: base + "/history",
      input: { summary: "List recent renders" },
    },
    {
      method: "GET",
      path: base + "/history/{id}",
      input: { summary: "Look up a prompt ID" },
    },
    {
      method: "DELETE",
      path: base + "/history/{id}",
      input: { summary: "Delete an archived render" },
    },
    {
      method: "GET",
      path: base + "/view",
      input: {
        summary: "Preview an archived output",
        query: [{ name: "filename", required: true, example: "prompt-id.mp4" }],
      },
    },
    {
      method: "POST",
      path: base + "/interrupt",
      input: {
        summary: "Interrupt this render only",
        body: { prompt_id: "replace-with-job-id" },
      },
    },
  ];
}
function setupStudio() {
  const g = structuredClone(wanGraph);
  for (const [id, value] of Object.entries({
    scene: g[4].inputs.text,
    narration: "",
    voice: g[10].inputs.voice,
    resolution: g[6].inputs.width,
    frames: g[6].inputs.length,
    steps: g[8].inputs.steps,
    seed: g[8].inputs.seed,
  }))
    $(id).value = value;
  $("studio").oninput = () => {
    const width = Number($("resolution").value),
      length = Number($("frames").value);
    g[4].inputs.text = $("scene").value;
    Object.assign(g[6].inputs, {
      width,
      height: { 416: 256, 640: 352, 768: 448 }[width],
      length,
    });
    Object.assign(g[8].inputs, {
      seed: Number($("seed").value),
      steps: Number($("steps").value),
    });
    Object.assign(g[10].inputs, {
      text: $("narration").value,
      voice: $("voice").value,
      frames: length,
    });
    $("payload").value = $("graph").textContent = JSON.stringify(
      { prompt: g },
      null,
      2,
    );
    previewRequest();
  };
  $("studio").oninput();
}
function clearClip() {
  if (mediaUrl) URL.revokeObjectURL(mediaUrl);
  mediaUrl = null;
  $("clip").pause();
  $("clip").removeAttribute("src");
  $("clip").load();
  $("stillClip").removeAttribute("src");
  $("downloadClip").removeAttribute("href");
  $("clip").hidden = $("stillClip").hidden = $("downloadClip").hidden = true;
}
function closeVideo() {
  videoSession?.abort();
  clearTimeout(renderTimer);
  clearClip();
  $("renders").hidden = true;
  $("renderList").replaceChildren();
  $("scene").value =
    $("narration").value =
    $("graph").textContent =
    $("renderNote").textContent =
      "";
  $("studio").oninput = null;
}
function openVideo() {
  videoSession = new AbortController();
  $("renders").hidden = false;
  loadWorkflowMeta();
  refreshRenders();
}
async function loadWorkflowMeta() {
  const signal = videoSession.signal;
  try {
    const data = await (await videoRequest("workflow", signal)).json();
    if (signal.aborted || !data.workflow) return;
    if (data.workflow.name !== "Wan 2.2 · Thai narration") {
      operations[0].studio = false;
      operations[0].input.summary = data.workflow.name;
      operations[0].input.body = { prompt: data.prompt };
      if (currentOperation === operations[0]) {
        $("studio").hidden = true;
        $("rawBodyWrap").hidden = false;
        $("rawBodyWrap").open = true;
        $("bodyLabel").hidden = false;
        $("execute").textContent = "Submit workflow";
        $("routeSummary").textContent = data.workflow.name;
        $("payload").value = JSON.stringify({ prompt: data.prompt }, null, 2);
        previewRequest();
      }
    }
  } catch {
    /* Fall back to default embedded template. */
  }
}
async function videoRequest(path, signal, body, method) {
  const res = await fetch("/comfy/" + selectedService.id + "/" + path, {
    method: method || (body ? "POST" : "GET"),
    body: body && JSON.stringify(body),
    headers: {
      Authorization: "Bearer " + accessKey,
      ...(body ? { "Content-Type": "application/json" } : {}),
    },
    redirect: "error",
    signal,
  });
  if (!res.ok) throw Error("HTTP " + res.status);
  return res;
}
async function showClip(response, signal) {
  const type = response.headers.get("content-type")?.split(";")[0] || "video/mp4";
  const blob = await response.blob();
  if (signal.aborted) return;
  clearClip();
  mediaUrl = URL.createObjectURL(blob);
  const ext =
    {
      "image/png": "png",
      "image/webp": "webp",
      "image/jpeg": "jpg",
      "video/mp4": "mp4",
    }[type] || "mp4";
  $("downloadClip").href = mediaUrl;
  $("downloadClip").download = selectedService.id + "." + ext;
  $("downloadClip").textContent = type.startsWith("image/")
    ? "Download image"
    : "Download MP4";
  $("downloadClip").hidden = false;
  if (type.startsWith("image/")) {
    $("stillClip").src = mediaUrl;
    $("stillClip").hidden = false;
    $("stillClip").scrollIntoView({ block: "nearest" });
  } else {
    $("clip").src = mediaUrl;
    $("clip").hidden = false;
    $("clip").scrollIntoView({ block: "nearest" });
  }
}
function outputFile(job) {
  for (const out of Object.values(job.outputs || {})) {
    for (const items of Object.values(out || {})) {
      if (Array.isArray(items) && items[0]?.filename) return items[0].filename;
    }
  }
  return job.prompt_id + ".mp4";
}
async function refreshRenders() {
  const signal = videoSession.signal;
  clearTimeout(renderTimer);
  let delay = 2000;
  try {
    const [histRes, queueRes] = await Promise.all([
      videoRequest("history", signal),
      videoRequest("queue", signal).catch(() => null),
    ]);
    const jobs = Object.values(await histRes.json()).sort(
      (a, b) => b.created - a.created,
    );
    const queue = queueRes ? await queueRes.json() : null;
    if (signal.aborted) return;
    const running = jobs.some((job) => job.status.status_str === "running");
    delay = running ? 1500 : 10000;
    const archive = queue?.archive;
    const usage =
      archive && archive.stored_bytes > 0
        ? " · Archive " +
          (archive.stored_bytes / 1048576).toFixed(1) +
          " / " +
          Math.round(archive.max_bytes / 1048576) +
          " MiB"
        : "";
    $("renderNote").textContent =
      (running
        ? "Rendering continues if you close this window."
        : jobs.length
          ? "Select a completed render to preview or download."
          : "No renders yet.") + usage;
    $("renderList").replaceChildren(
      ...jobs.map((job) => {
        const id = job.prompt_id,
          state = job.status.status_str;
        const status = job.progress
          ? "Step " + job.progress.value + " / " + job.progress.max
          : state === "narration_error"
            ? "Check the Thai text and clip length"
            : state === "expired"
              ? "Expired by archive limit"
              : state.replaceAll("_", " ");
        const row = node("div", "", "renderRow");
        row.append(
          pair(
            new Date(job.created * 1000).toLocaleString() + " · " + status,
            id,
          ),
        );
        const btns = node("div", "", "actions");
        if (state === "running") {
          btns.append(
            button("Interrupt", async () => {
              try {
                if (!confirm("Interrupt this render?")) return;
                await videoRequest("interrupt", signal, { prompt_id: id });
              } catch (e) {
                if (!signal.aborted) $("renderNote").textContent = e.message;
              }
            }),
          );
        } else {
          if (state === "success") {
            const file = outputFile(job);
            btns.append(
              button("Preview", async () => {
                try {
                  await showClip(
                    await videoRequest(
                      "view?filename=" + encodeURIComponent(file),
                      signal,
                    ),
                    signal,
                  );
                } catch (e) {
                  if (!signal.aborted) $("renderNote").textContent = e.message;
                }
              }),
            );
          }
          btns.append(
            button("Delete", async () => {
              try {
                if (!confirm("Delete this render from the archive?")) return;
                await videoRequest(
                  "history/" + encodeURIComponent(id),
                  signal,
                  undefined,
                  "DELETE",
                );
                refreshRenders();
              } catch (e) {
                if (!signal.aborted) $("renderNote").textContent = e.message;
              }
            }),
          );
        }
        row.append(btns);
        return row;
      }),
    );
  } catch {
    if (!signal.aborted)
      $("renderNote").textContent = "Could not load history. Retrying.";
  }
  if (!signal.aborted) {
    clearTimeout(renderTimer);
    renderTimer = setTimeout(refreshRenders, delay);
  }
}
