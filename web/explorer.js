// Auth belongs to one open dialog. The gateway and upstream never share a token.
"use strict";
const apiDialog = $("apiExplorer");
let selectedService,
  operations,
  currentOperation,
  accessKey = "",
  runController,
  authController,
  audioUrl,
  detectImageUrl,
  imageReader;
const SAMPLE_PNG_URI =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
const verbHasBody = (method) => ["POST", "PUT", "PATCH"].includes(method);
const chatTemplate = (model) => ({
  model,
  messages: [
    {
      role: "user",
      content: "What is 17 times 19? Reply with the number only.",
    },
  ],
  stream: false,
  max_tokens: 256,
});
function exploreService(spec, video = false) {
  selectedService = spec;
  $("apiTitle").textContent = spec.name + " · API";
  operations =
    spec.protocol === "comfy"
      ? videoOperations(spec.id)
      : spec.operations.length
        ? spec.operations.map((o) => ({
            ...o,
            path: "/services/" + spec.id + o.path,
          }))
        : [
            ...spec.aliases.flatMap((alias) => {
              const operation = (endpoint, summary, body) => ({
                method: "POST",
                path: "/v1/" + endpoint,
                input: { summary: summary + " · " + alias, body },
                alias,
              });
              if (spec.protocol === "embeddings")
                return [
                  operation("embeddings", "Create embeddings", {
                    model: alias,
                    input: [
                      "query: morning on the river",
                      "passage: a quiet river at dawn",
                    ],
                    encoding_format: "float",
                  }),
                ];
              if (spec.protocol === "speech")
                return [
                  operation("audio/speech", "Synthesize speech", {
                    model: alias,
                    input: "123",
                    voice: "female",
                    response_format: "wav",
                    speed: 1.0,
                  }),
                ];
              if (spec.protocol === "detection")
                return [
                  operation("detections", "Detect objects in an image", {
                    model: alias,
                    image: SAMPLE_PNG_URI,
                    threshold: 0.5,
                    max_detections: 20,
                  }),
                ];
              const list = [
                operation(
                  "chat/completions",
                  "Chat completions",
                  chatTemplate(alias),
                ),
              ];
              if (spec.protocol === "chat_responses")
                list.push(
                  operation("responses", "Stateless response", {
                    model: alias,
                    input: "What is 17 times 19? Reply with the number only.",
                    store: false,
                    stream: false,
                    max_output_tokens: 256,
                  }),
                );
              return list;
            }),
            {
              method: "GET",
              path: "/v1/models",
              input: { summary: "List all enabled model aliases" },
            },
          ];
  $("operation").replaceChildren(
    ...operations.map(
      (o, i) =>
        new Option(
          o.method + " " + o.path + (o.alias ? " · " + o.alias : ""),
          i,
        ),
    ),
  );
  if (spec.protocol === "comfy" && !video) $("operation").value = "1";
  $("apiHint").textContent = !spec.enabled
    ? "Disabled. Enable this service to send requests."
    : spec.backend === "mock"
      ? "Mock service · returns synthetic data. No upstream credentials required."
      : "Live service · a request can start the engine and change upstream data.";
  resetAuthorization();
  renderOperation();
  if (snapshot.session) {
    accessKey = token;
    $("authorizeForm").hidden = true;
    $("authorized").hidden = false;
    $("forget").hidden = true;
    $("authorized").querySelector("strong").textContent =
      "Signed in as " + snapshot.username;
    $("authNote").textContent =
      "Using your service permissions. External services may require their own credentials.";
    if (spec.protocol === "comfy") openVideo();
  }
  apiDialog.showModal();
  apiDialog.querySelector(".apiBody").scrollTop = 0;
}
function clearAudio() {
  if (audioUrl) URL.revokeObjectURL(audioUrl);
  audioUrl = null;
  $("audioClip").pause();
  $("audioClip").removeAttribute("src");
  $("audioClip").load();
  $("downloadAudio").removeAttribute("href");
  $("audioPreview").hidden = true;
}
function cancelImageRead() {
  imageReader?.abort();
  imageReader = null;
  $("detectFile").value = "";
  $("detectFile").setCustomValidity("");
}
function clearDetectCanvas() {
  if (detectImageUrl) URL.revokeObjectURL(detectImageUrl);
  detectImageUrl = null;
  $("detectCanvas").hidden = true;
  $("detectCanvas").width = 0;
  $("detectBadges").replaceChildren();
}
function dataUriToBlobUrl(uri) {
  const match = /^data:(image\/[a-zA-Z0-9.+-]+);base64,(.+)$/.exec(uri || "");
  if (!match) return null;
  const bin = atob(match[2].replace(/\s+/g, ""));
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
  return URL.createObjectURL(new Blob([bytes], { type: match[1] }));
}
function drawDetections(dataUri, items = []) {
  clearDetectCanvas();
  const url = dataUriToBlobUrl(dataUri);
  if (!url) return;
  detectImageUrl = url;
  const img = new Image();
  img.onload = () => {
    if (detectImageUrl !== url) return;
    if (img.naturalWidth <= 2 && img.naturalHeight <= 2 && !items.length)
      return;
    const canvas = $("detectCanvas");
    canvas.width = img.naturalWidth;
    canvas.height = img.naturalHeight;
    const ctx = canvas.getContext("2d");
    ctx.drawImage(img, 0, 0);
    const colors = [
      "#176151",
      "#2f8f7b",
      "#e06c3a",
      "#3f7ae0",
      "#a84ab8",
      "#d6455d",
    ];
    const lw = Math.max(
      2,
      Math.round(Math.min(canvas.width, canvas.height) / 140),
    );
    const fontPx = Math.max(12, Math.round(canvas.width / 38));
    ctx.font = `600 ${fontPx}px system-ui, sans-serif`;
    items.forEach((d, idx) => {
      const b = d.box;
      if (!b) return;
      const color = colors[idx % colors.length];
      ctx.strokeStyle = color;
      ctx.lineWidth = lw;
      const w = Math.max(1, b.x2 - b.x1);
      const h = Math.max(1, b.y2 - b.y1);
      ctx.strokeRect(b.x1, b.y1, w, h);
      const text =
        d.label +
        (typeof d.confidence === "number"
          ? " " + Math.round(d.confidence * 100) + "%"
          : "");
      const tw = ctx.measureText(text).width + 10;
      const th = fontPx + 8;
      const ty = Math.max(0, b.y1 - th);
      ctx.fillStyle = color;
      ctx.fillRect(b.x1, ty, tw, th);
      ctx.fillStyle = "#ffffff";
      ctx.fillText(text, b.x1 + 5, ty + fontPx);
    });
    canvas.hidden = false;
    $("detectBadges").replaceChildren(
      ...items.map((d) =>
        node(
          "span",
          d.label +
            (typeof d.confidence === "number"
              ? " · " + Math.round(d.confidence * 100) + "%"
              : ""),
          "metaChip activeChip",
        ),
      ),
    );
  };
  img.src = url;
}
function resetAuthorization() {
  closeVideo();
  clearAudio();
  clearDetectCanvas();
  cancelImageRead();
  authController?.abort();
  runController?.abort();
  runController = null;
  $("cancelRequest").hidden = true;
  for (const id of ["resetRequest", "operation", "scheme"])
    $(id).disabled = false;
  for (const id of ["gChatPrompt", "gSpeechText", "gEmbedTexts"])
    $(id).value = "";
  accessKey = "";
  $("upKey").value = $("upUser").value = $("gatewayKey").value = "";
  $("authorizeForm").hidden = false;
  $("authorized").hidden = true;
  $("authNote").textContent =
    "Use the inference token, separate from admin access. Credentials are cleared when this dialog closes.";
  $("authorize").disabled = false;
  $("responseBody").hidden = true;
  $("responseBody").textContent = $("responseStatus").textContent = "";
}
$("authorizeForm").onsubmit = async (e) => {
  e.preventDefault();
  const key = $("gatewayKey")
    .value.trim()
    .replace(/^Bearer\s+/i, "");
  $("gatewayKey").value = "";
  if (!key || key === token) {
    $("authNote").textContent = "Use the inference token for this gateway.";
    return;
  }
  const controller = (authController = new AbortController());
  $("authorize").disabled = true;
  try {
    const res = await fetch("/v1/models", {
      headers: { Authorization: "Bearer " + key },
      signal: controller.signal,
      redirect: "error",
      credentials: "omit",
    });
    if (controller.signal.aborted) return;
    if (!res.ok) throw Error();
    accessKey = key;
    if (selectedService.protocol === "comfy") {
      openVideo();
    }
    $("authorizeForm").hidden = true;
    $("authorized").hidden = false;
    $("authNote").textContent =
      "Verified via GET /v1/models. Authorization lasts until logout or close.";
    $("apiError").textContent = "";
  } catch {
    if (!controller.signal.aborted)
      $("authNote").textContent =
        "Authorization failed. Check the inference token and gateway.";
  } finally {
    if (!controller.signal.aborted) $("authorize").disabled = false;
  }
};
$("exitApi").onclick = () => apiDialog.close();
apiDialog.onclose = () => {
  resetAuthorization();
  $("payload").value =
    $("curlText").textContent =
    $("apiError").textContent =
      "";
  $("parameters").replaceChildren();
};
$("forget").onclick = () => {
  resetAuthorization();
  renderOperation();
};
function syncGuidedFromPayload() {
  let data;
  try {
    data = JSON.parse($("payload").value || "{}");
  } catch {
    return;
  }
  if (!data || typeof data !== "object" || Array.isArray(data)) return;
  const p = currentOperation?.path;
  if (p === "/v1/chat/completions" || p === "/v1/responses") {
    const text =
      p === "/v1/responses" ? data.input : lastUserMessage(data)?.content;
    const simple = typeof text === "string";
    $("gChatPrompt").disabled = !simple;
    $("gChatPrompt").placeholder = simple
      ? "Enter a message"
      : "Edit structured input in the JSON body";
    $("gChatPrompt").value = simple ? text : "";
    $("gChatStream").checked = !!data.stream;
    $("gChatTokens").value =
      (p === "/v1/responses" ? data.max_output_tokens : data.max_tokens) || 256;
  } else if (p === "/v1/audio/speech") {
    $("gSpeechText").value = data.input || "";
    $("gSpeechVoice").value = data.voice || "";
    if (data.response_format) $("gSpeechFormat").value = data.response_format;
    $("gSpeechSpeed").value = data.speed ?? 1.0;
    $("gSpeechSpeedVal").textContent =
      Number($("gSpeechSpeed").value).toFixed(2) + "×";
  } else if (p === "/v1/embeddings") {
    const strings = Array.isArray(data.input) ? data.input : [data.input];
    const editable = strings.every(
      (v) => typeof v === "string" && !/[\n\r]/.test(v),
    );
    $("gEmbedTexts").disabled = !editable;
    $("gEmbedTexts").placeholder = editable
      ? "One text per line"
      : "Edit structured input in the JSON body";
    $("gEmbedTexts").value = editable ? strings.join("\n") : "";
    $("gEmbedFormat").value = data.encoding_format || "float";
  } else if (p === "/v1/detections") {
    $("gDetectThresh").value = data.threshold ?? 0.5;
    $("gDetectThreshVal").textContent = Number(
      $("gDetectThresh").value,
    ).toFixed(2);
    $("gDetectMax").value = data.max_detections ?? 20;
  }
}
function lastUserMessage(data) {
  return Array.isArray(data.messages)
    ? data.messages.findLast((m) => m?.role === "user")
    : undefined;
}
// Patch only the edited field. The JSON editor can hold richer input than the form.
function updatePayloadFromGuided({ target }) {
  let data;
  try {
    data = JSON.parse($("payload").value);
    if (!data || typeof data !== "object" || Array.isArray(data)) throw Error();
  } catch {
    $("apiError").textContent =
      "Fix the JSON request body before editing the form.";
    return;
  }
  const responses = currentOperation.path === "/v1/responses";
  switch (target.id) {
    case "gChatPrompt":
      if (responses) data.input = target.value;
      else {
        const message = lastUserMessage(data);
        if (!message || typeof message.content !== "string") return;
        message.content = target.value;
      }
      break;
    case "gChatStream":
      data.stream = target.checked;
      break;
    case "gChatTokens":
      data[responses ? "max_output_tokens" : "max_tokens"] =
        Number(target.value) || 256;
      break;
    case "gSpeechText":
      data.input = target.value;
      break;
    case "gSpeechVoice":
      data.voice = target.value;
      break;
    case "gSpeechFormat":
      data.response_format = target.value;
      break;
    case "gSpeechSpeed":
      data.speed = Number(target.value);
      $("gSpeechSpeedVal").textContent = data.speed.toFixed(2) + "×";
      break;
    case "gEmbedTexts":
      data.input = target.value
        .split("\n")
        .map((s) => s.trim())
        .filter(Boolean);
      break;
    case "gEmbedFormat":
      data.encoding_format = target.value;
      break;
    case "gDetectThresh":
      data.threshold = Number(target.value);
      $("gDetectThreshVal").textContent = data.threshold.toFixed(2);
      break;
    case "gDetectMax":
      data.max_detections = Number(target.value) || 20;
      break;
  }
  $("payload").value = JSON.stringify(data, null, 2);
  previewRequest();
}
for (const id of [
  "gChatPrompt",
  "gChatStream",
  "gChatTokens",
  "gSpeechText",
  "gSpeechVoice",
  "gSpeechFormat",
  "gSpeechSpeed",
  "gEmbedTexts",
  "gEmbedFormat",
  "gDetectThresh",
  "gDetectMax",
]) {
  $(id).addEventListener("input", updatePayloadFromGuided);
  $(id).addEventListener("change", updatePayloadFromGuided);
}
function renderOperation() {
  const op = (currentOperation = operations[Number($("operation").value)]);
  $("verb").textContent = op.method;
  $("routeSummary").textContent = op.input?.summary || "";
  const input = op.input || {};
  const auth = selectedService.backend === "mock" ? [] : input.auth || [];
  $("upCredentials").hidden = !auth.length;
  $("scheme").replaceChildren(
    ...auth.map(
      (a) =>
        new Option(
          {
            bearer: "HTTP Bearer",
            basic: "HTTP Basic",
            header: "API key · " + a.name,
            unsupported: "Unsupported requirement",
            anonymous: "No upstream credentials",
          }[a.kind],
          a.kind,
        ),
    ),
  );
  $("parameters").replaceChildren();
  const parts = Array.from(
    new Set(Array.from(op.path.matchAll(/\{([^}]+)\}/g), (m) => m[1])),
  );
  function parameter(name, kind, required, value) {
    const label = node(
      "label",
      name + " · " + kind + (required ? " (required)" : ""),
    );
    const control = node("input", "");
    control.dataset.param = name;
    control.dataset.kind = kind;
    control.required = required;
    control.value = value;
    control.autocomplete = "off";
    control.oninput = previewRequest;
    label.append(control);
    $("parameters").append(label);
  }
  for (const part of parts) parameter(part, "path", true, "1");
  for (const q of input.query || [])
    parameter(q.name, "query", q.required, q.example);
  $("payload").value = JSON.stringify(input.body ?? {}, null, 2);
  $("payload").readOnly = !!op.render;
  approvedFields(op);
  const showBody =
    !op.studio &&
    (verbHasBody(op.method) ||
      (op.method === "DELETE" && input.body !== undefined));
  const isChat =
    op.path === "/v1/chat/completions" || op.path === "/v1/responses";
  const isSpeech = op.path === "/v1/audio/speech";
  const isEmbed = op.path === "/v1/embeddings";
  const isDetect = op.path === "/v1/detections";
  const hasGuided = isChat || isSpeech || isEmbed || isDetect;
  $("guidedChat").hidden = !isChat;
  $("guidedSpeech").hidden = !isSpeech;
  $("guidedEmbed").hidden = !isEmbed;
  $("detectHelper").hidden = !isDetect;
  $("rawBodyWrap").hidden = !showBody;
  $("rawBodyWrap").open =
    showBody && !hasGuided && !op.workflow?.inputs?.length;
  $("bodyLabel").hidden = !showBody;
  cancelImageRead();
  for (const container of [
    "guidedChat",
    "guidedSpeech",
    "guidedEmbed",
    "detectHelper",
    "studio",
  ]) {
    const section = $(container);
    const visible = container === "studio" ? !!op.studio : !section.hidden;
    for (const input of section.querySelectorAll("input,textarea,select"))
      input.disabled = !visible;
  }
  clearAudio();
  clearDetectCanvas();
  $("studio").hidden = !op.studio;
  $("execute").textContent = op.studio
    ? "Generate video"
    : op.render
      ? "Submit workflow"
      : "Try it out";
  if (op.studio) setupStudio();
  if (hasGuided) syncGuidedFromPayload();
  $("responseExample").hidden = op.example === undefined;
  $("exampleText").textContent = JSON.stringify(op.example ?? null, null, 2);
  $("apiError").textContent =
    $("responseStatus").textContent =
    $("responseBody").textContent =
      "";
  $("responseBody").hidden = true;
  $("curlBlock").open = $("responseExample").open = false;
  setScheme();
}
function setScheme() {
  const kind = $("scheme").value;
  $("upKey").value = $("upUser").value = "";
  $("upUserLabel").hidden = kind !== "basic";
  $("upKeyLabel").hidden = !["basic", "header", "bearer"].includes(kind);
  $("keyLabel").textContent =
    {
      basic: "Password",
      header: "API key",
      bearer: "Upstream token without Bearer",
    }[kind] || "";
  $("upNote").textContent =
    kind === "unsupported"
      ? "This security requirement cannot be forwarded. Choose a supported scheme."
      : "Sent only to the selected service when you execute. The upstream verifies this credential.";
  $("execute").disabled =
    !selectedService.enabled ||
    kind === "unsupported" ||
    !!currentOperation.workflowPending;
  previewRequest();
}
$("scheme").onchange = setScheme;
$("operation").onchange = $("resetRequest").onclick = renderOperation;
$("payload").oninput = () => {
  syncGuidedFromPayload();
  previewRequest();
};
function buildUrl() {
  let path = currentOperation.path;
  const query = new URLSearchParams();
  for (const input of $("parameters").querySelectorAll("input")) {
    const name = input.dataset.param;
    if (input.dataset.kind === "path") {
      if (
        !/^[a-zA-Z0-9_.~-]+$/.test(input.value) ||
        [".", ".."].includes(input.value)
      )
        throw Error(
          "Enter a single path segment using letters, digits, dots, underscores, hyphens or tildes.",
        );
      path = path.split("{" + name + "}").join(input.value);
    } else if (input.value) query.set(name, input.value);
  }
  return location.origin + path + (query.size ? "?" + query : "");
}
function quoteShell(s) {
  return "'" + s.split("'").join("'\\''") + "'";
}
function previewRequest() {
  $("apiError").textContent = "";
  try {
    const method = currentOperation.method;
    const url = buildUrl();
    $("endpoint").textContent = url;
    const args = [
      "curl -N -X " + method + " " + quoteShell(url),
      '-H "Authorization: Bearer $SERVESHIFTAI_API_TOKEN"',
    ];
    const extra = {
      bearer: '-H "X-ServeShift-Authorization: Bearer $UPSTREAM_TOKEN"',
      basic: '-H "X-ServeShift-Authorization: Basic $UPSTREAM_BASIC_BASE64"',
      header: '-H "X-ServeShift-Key: $UPSTREAM_API_KEY"',
    }[$("scheme").value];
    if (extra) args.push(extra);
    if (verbHasBody(method)) {
      args.push("-H 'Content-Type: application/json'");
      if ($("payload").value.trim())
        args.push("--data-raw " + quoteShell($("payload").value));
    }
    $("curlText").textContent = args.join(
      " " + String.fromCharCode(92, 10) + "  ",
    );
  } catch (e) {
    $("curlText").textContent = $("endpoint").textContent = "";
    $("apiError").textContent = e.message;
  }
}
function upstreamHeaders() {
  const kind = $("scheme").value;
  if (!kind || kind === "anonymous") return {};
  const secret = $("upKey").value;
  if (!secret || secret === accessKey || secret === token)
    throw Error("Enter a separate upstream credential.");
  if (kind === "header") return { "X-ServeShift-Key": secret };
  if (kind === "bearer")
    return { "X-ServeShift-Authorization": "Bearer " + secret };
  if (kind === "basic") {
    const name = $("upUser").value;
    if (!name || name.includes(":"))
      throw Error("Enter a username without a colon.");
    const data = new TextEncoder().encode(name + ":" + secret);
    return {
      "X-ServeShift-Authorization":
        "Basic " +
        btoa(Array.from(data, (b) => String.fromCharCode(b)).join("")),
    };
  }
  throw Error("Unsupported security scheme.");
}
$("detectFile").onchange = () => {
  const file = $("detectFile").files[0];
  if (!file) {
    cancelImageRead();
    return;
  }
  $("apiError").textContent = "";
  imageReader?.abort();
  imageReader = null;
  clearDetectCanvas();
  function fail(message) {
    $("apiError").textContent = message;
    $("detectFile").setCustomValidity(message);
  }
  if (!["image/png", "image/jpeg", "image/webp"].includes(file.type))
    return fail("Select a PNG, JPEG or WebP image.");
  if (file.size > 6 * 1024 * 1024)
    return fail("Select an image smaller than 6 MiB.");
  $("detectFile").setCustomValidity("Wait for image loading to finish.");
  const reader = (imageReader = new FileReader());
  reader.onerror = () => {
    if (imageReader === reader)
      fail("Could not read the image. Select another file.");
  };
  reader.onload = () => {
    if (reader !== imageReader) return;
    imageReader = null;
    try {
      const data = JSON.parse($("payload").value || "{}");
      data.image = reader.result;
      const text = JSON.stringify(data, null, 2);
      if (new Blob([text]).size > 8 * 1024 * 1024) {
        return fail(
          "The encoded request exceeds 8 MiB. Select a smaller image.",
        );
      }
      $("detectFile").setCustomValidity("");
      $("payload").value = text;
      drawDetections(reader.result, []);
      previewRequest();
    } catch {
      fail("Check the JSON request body and reselect the file.");
    }
  };
  reader.readAsDataURL(file);
};
$("apiForm").onsubmit = async (event) => {
  event.preventDefault();
  $("apiError").textContent = "";
  if (currentOperation.workflowPending) {
    $("apiError").textContent = "Wait for the approved workflow.";
    return;
  }
  if (!accessKey) {
    $("gatewayKey").focus();
    $("apiError").textContent = "Authorize with the inference token first.";
    return;
  }
  const start = performance.now();
  const request = (runController = new AbortController());
  const method = currentOperation.method;
  let code = "Waiting",
    timer;
  function timing() {
    if (runController !== request) return;
    $("responseStatus").textContent =
      code + " · " + Math.round(performance.now() - start) + " ms";
  }
  try {
    const url = buildUrl();
    const headers = {
      Authorization: inferenceAuth(accessKey),
      ...upstreamHeaders(),
    };
    let body;
    let parsedReq = null;
    if (!$("rawBodyWrap").hidden && $("payload").value.trim()) {
      body = $("payload").value;
      try {
        parsedReq = JSON.parse(body);
      } catch {
        throw Error("Check the JSON request body.");
      }
      headers["Content-Type"] = "application/json";
    } else if (currentOperation.studio && $("payload").value.trim()) {
      body = $("payload").value;
      headers["Content-Type"] = "application/json";
    }
    if (
      selectedService.backend !== "mock" &&
      ["DELETE", "PATCH", "PUT"].includes(method) &&
      !confirm("Send " + method + " to this live service?")
    )
      return;
    for (const id of ["execute", "resetRequest", "operation", "scheme"])
      $(id).disabled = true;
    $("cancelRequest").hidden = false;
    $("responseBody").hidden = false;
    $("responseBody").textContent = "";
    timing();
    timer = setInterval(timing, 200);
    clearAudio();
    const res = await fetch(url, {
      headers,
      method,
      body,
      redirect: "error",
      credentials: "omit",
      signal: request.signal,
    });
    const type = res.headers.get("content-type")?.split(";")[0] || "";
    code = "HTTP " + res.status + " · " + type;
    if (
      (type === "video/mp4" || type.startsWith("image/")) &&
      res.ok &&
      selectedService.protocol === "comfy"
    ) {
      await showClip(res, request.signal);
      $("responseBody").textContent = "Output loaded in Recent renders.";
      return;
    }
    if (type.startsWith("audio/") && res.ok) {
      const blob = await res.blob();
      if (request.signal.aborted) return;
      clearAudio();
      audioUrl = URL.createObjectURL(blob);
      const ext =
        {
          "audio/wav": "wav",
          "audio/mpeg": "mp3",
          "audio/ogg": "ogg",
          "audio/opus": "opus",
          "audio/aac": "aac",
          "audio/flac": "flac",
          "audio/pcm": "pcm",
        }[type] || "bin";
      $("audioClip").src = $("downloadAudio").href = audioUrl;
      $("downloadAudio").download = selectedService.id + "." + ext;
      $("audioPreview").hidden = false;
      $("responseBody").textContent =
        "Synthesized audio (" + blob.size + " bytes · " + type + ").";
      return;
    }
    const reader = res.body?.getReader();
    const decoder = new TextDecoder();
    let raw = "";
    if (reader)
      while (true) {
        const { value, done } = await reader.read();
        if (done) break;
        raw += decoder.decode(value, { stream: true });
        if (raw.length > 256000) {
          raw = raw.slice(0, 256000) + "\n[Preview limit reached]";
          await reader.cancel();
          break;
        }
        if (request.signal.aborted) return;
        if (type === "text/event-stream") $("responseBody").textContent = raw;
      }
    if (request.signal.aborted) return;
    raw += decoder.decode();
    if (res.ok && currentOperation.render && !request.signal.aborted) {
      refreshRenders();
      $("renders").scrollIntoView({ block: "nearest" });
    }
    if (type === "application/json")
      try {
        const parsed = JSON.parse(raw);
        if (
          res.ok &&
          currentOperation.path === "/v1/detections" &&
          parsedReq?.image &&
          Array.isArray(parsed.data)
        ) {
          drawDetections(parsedReq.image, parsed.data);
        }
        raw = JSON.stringify(parsed, null, 2);
      } catch {}
    if (!request.signal.aborted)
      $("responseBody").textContent = raw || "Empty response";
  } catch (e) {
    if (request.signal.aborted) code = "Cancelled";
    else {
      code = "Error";
      $("apiError").textContent = e.message;
    }
  } finally {
    if (timer) clearInterval(timer);
    if (apiDialog.open && runController === request) {
      timing();
      for (const id of ["execute", "resetRequest", "operation", "scheme"])
        $(id).disabled = false;
      $("cancelRequest").hidden = true;
    }
  }
};
$("cancelRequest").onclick = () => runController?.abort();
for (const [id, source] of [
  ["copyEndpoint", "endpoint"],
  ["copyCurl", "curlText"],
]) {
  $(id).onclick = async () => {
    const old = $(id).textContent;
    try {
      await navigator.clipboard.writeText($(source).textContent);
      $(id).textContent = "Copied";
      setTimeout(() => ($(id).textContent = old), 1200);
    } catch {
      $("apiError").textContent =
        "Clipboard unavailable. Select the text to copy.";
    }
  };
}
$("downloadSchema").onclick = async () => {
  try {
    const doc = await request(
      "services/" + selectedService.id + "/openapi.json",
    );
    doc.servers = [{ url: location.origin }];
    const a = node("a", "");
    a.href = URL.createObjectURL(
      new Blob([JSON.stringify(doc, null, 2)], { type: "application/json" }),
    );
    a.download = selectedService.id + ".openapi.json";
    a.click();
    setTimeout(() => URL.revokeObjectURL(a.href), 1500);
  } catch (e) {
    $("apiError").textContent = e.message;
  }
};
