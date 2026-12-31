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
        summary: "Wan 2.2 · Generate a video with optional Thai speech",
        body: { prompt: wanGraph },
      },
    },
    {
      method: "GET",
      path: base + "/workflow",
      input: { summary: "Get the approved ComfyUI graph" },
    },
    {
      method: "GET",
      path: base + "/queue",
      input: { summary: "Show active render IDs and gateway backlog" },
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
      method: "GET",
      path: base + "/view",
      input: {
        summary: "Preview a completed MP4",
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
  $("downloadClip").removeAttribute("href");
  $("clip").hidden = $("downloadClip").hidden = true;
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
  refreshRenders();
}
async function videoRequest(path, signal, body) {
  const res = await fetch("/comfy/" + selectedService.id + "/" + path, {
    method: body ? "POST" : "GET",
    body: body && JSON.stringify(body),
    headers: {
      Authorization: "Bearer " + accessKey,
      "Content-Type": "application/json",
    },
    redirect: "error",
    signal,
  });
  if (!res.ok) throw Error("HTTP " + res.status);
  return res;
}
async function showClip(response, signal) {
  const blob = await response.blob();
  if (signal.aborted) return;
  clearClip();
  mediaUrl = URL.createObjectURL(blob);
  $("clip").src = $("downloadClip").href = mediaUrl;
  $("downloadClip").download = selectedService.id + ".mp4";
  $("clip").hidden = $("downloadClip").hidden = false;
  $("clip").scrollIntoView({ block: "nearest" });
}
async function refreshRenders() {
  const signal = videoSession.signal;
  clearTimeout(renderTimer);
  let delay = 2000;
  try {
    const jobs = Object.values(
      await (await videoRequest("history", signal)).json(),
    ).sort((a, b) => b.created - a.created);
    if (signal.aborted) return;
    const running = jobs.some((job) => job.status.status_str === "running");
    delay = running ? 1500 : 10000;
    $("renderNote").textContent = running
      ? "Rendering continues if you close this window."
      : jobs.length
        ? "Select a completed render to preview or download."
        : "No renders yet.";
    $("renderList").replaceChildren(
      ...jobs.map((job) => {
        const id = job.prompt_id,
          state = job.status.status_str;
        const status = job.progress
          ? "Step " + job.progress.value + " / " + job.progress.max
          : state === "narration_error"
            ? "Check the Thai text and clip length"
            : state.replaceAll("_", " ");
        const row = node("div", "", "renderRow");
        row.append(
          pair(
            new Date(job.created * 1000).toLocaleString() + " · " + status,
            id,
          ),
        );
        if (state === "running" || state === "success")
          row.append(
            button(state === "running" ? "Interrupt" : "Preview", async () => {
              try {
                if (state === "running") {
                  if (!confirm("Interrupt this render?")) return;
                  await videoRequest("interrupt", signal, { prompt_id: id });
                } else
                  await showClip(
                    await videoRequest(
                      "view?filename=" + encodeURIComponent(id + ".mp4"),
                      signal,
                    ),
                    signal,
                  );
              } catch (e) {
                if (!signal.aborted) $("renderNote").textContent = e.message;
              }
            }),
          );
        return row;
      }),
    );
  } catch (e) {
    if (!signal.aborted)
      $("renderNote").textContent = "Could not load history. Retrying.";
  }
  if (!signal.aborted) {
    clearTimeout(renderTimer);
    renderTimer = setTimeout(refreshRenders, delay);
  }
}
