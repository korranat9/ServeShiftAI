"use strict";
let invitation = "";
if (location.hash.startsWith("#setup=")) {
  const ticket = location.hash.slice(7);
  history.replaceState(null, "", location.pathname);
  if (/^[a-f0-9]{64}$/.test(ticket)) invitation = "Setup " + ticket;
}
const $ = (id) => document.getElementById(id);
const theme = $("theme");
const systemDark = matchMedia("(prefers-color-scheme: dark)");
function applyTheme() {
  document.documentElement.dataset.theme =
    theme.value === "system"
      ? systemDark.matches
        ? "dark"
        : "light"
      : theme.value;
}
try {
  const saved = localStorage.getItem("serveshiftai.theme");
  if (["light", "dark", "system"].includes(saved)) theme.value = saved;
} catch {
  /* Use the system preference if storage is unavailable. */
}
theme.onchange = () => {
  applyTheme();
  try {
    localStorage.setItem("serveshiftai.theme", theme.value);
  } catch {
    /* Session only. */
  }
};
systemDark.addEventListener("change", applyTheme);
applyTheme();
const editor = $("editor");
const form = $("serviceForm");
const field = (name) => form.elements.namedItem(name);
let token = "",
  snapshot,
  draft,
  editing,
  idTouched = false,
  modelTouched = false,
  generation = 0,
  timer;

function node(tag, text, cls = "") {
  const e = document.createElement(tag);
  e.textContent = text;
  e.className = cls;
  return e;
}
function pair(title, subtitle) {
  const box = node("div", "");
  box.append(node("strong", title), node("small", subtitle));
  return box;
}
function button(text, handler, disabled = false) {
  const e = node("button", text);
  e.type = "button";
  e.onclick = handler;
  e.disabled = disabled;
  return e;
}
function message(text = "") {
  $("notice").hidden = !text;
  $("notice").textContent = text;
}
function slugify(text) {
  return text
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 48);
}
function fmtDuration(ms) {
  const n = Number(ms);
  if (!Number.isFinite(n) || n < 0) return "";
  if (n === 0) return "immediate";
  if (n < 1000) return n + " ms";
  const s = n / 1000;
  if (s < 60) return (Number.isInteger(s) ? s : s.toFixed(1)) + " s";
  const m = s / 60;
  if (m < 60) return (Number.isInteger(m) ? m : m.toFixed(1)) + " min";
  const h = m / 60;
  return (Number.isInteger(h) ? h : h.toFixed(1)) + " hr";
}
function fmtGib(mib) {
  const n = Number(mib);
  if (!Number.isFinite(n) || n <= 0) return "0 GiB";
  return (n / 1024).toFixed(n % 1024 === 0 ? 0 : 1) + " GiB";
}
function pickUnusedPort(preferred) {
  const used = new Set(
    (draft?.services || []).map((s) => s.port).filter(Boolean),
  );
  for (const port of Object.values(snapshot.profiles)) used.add(port);
  if (location.port) used.add(Number(location.port));
  let port = preferred;
  while (used.has(port) && port < 65500) port++;
  return port;
}
const errors = {
  401: "The admin token was rejected.",
  403: "Your current role does not allow this action.",
  502: "Model verification failed. Check the source, size, checksum and destination.",
  409: "Busy service, insufficient capacity or outdated settings. Check reservations and reopen the editor.",
  422: "Check service IDs, aliases, GPU eligibility, resource limits and approved profiles.",
  400: "Some fields are missing or invalid.",
};
async function request(path, method = "GET", payload) {
  const res = await fetch("/admin/" + path, {
    method,
    headers: {
      Authorization: "Bearer " + token,
      "Content-Type":
        typeof payload === "string" ? "text/plain" : "application/json",
    },
    body: typeof payload === "string" ? payload : JSON.stringify(payload),
    signal: AbortSignal.timeout(path.startsWith("packages/") ? 7200000 : path === "maintenance" ? 120000 : 6000),
  });
  if (!res.ok)
    throw Error(errors[res.status] || "Gateway unavailable. Try again.");
  return res.status === 202 ? null : res.json();
}
function navigate() {
  const page = ["services", "queue", "settings"].includes(
    location.hash.slice(1),
  )
    ? location.hash.slice(1)
    : "overview";
  for (const section of ["overview", "services", "queue", "settings"])
    $(section).hidden = page !== section;
  $("serviceCommands").hidden = page !== "services";
  $("seeServices").hidden = page !== "overview";
  window.scrollTo(0, 0);
  $("title").textContent = page[0].toUpperCase() + page.slice(1);
  document.querySelectorAll("nav a").forEach((a) => {
    if (a.hash === "#" + page) a.setAttribute("aria-current", "page");
    else a.removeAttribute("aria-current");
  });
}
window.addEventListener("hashchange", () => {
  // A launcher may reuse a tab that already has the dashboard loaded.
  if (/^#setup=[a-f0-9]{64}$/.test(location.hash)) location.reload();
  else navigate();
});

const expanded = new Set();
let previous;
const friendly = {
  slots: "All service slots are in use",
  cpu: "Waiting for CPU capacity",
  ram: "Waiting for available RAM",
  vram_or_affinity: "Waiting for eligible GPUs and free VRAM",
  telemetry: "Waiting for hardware readings",
  paused: "Paused",
  commands_disabled: "Host commands disabled",
  thermal_pause: "Thermal cooldown",
  temperature: "Waiting for a cool GPU with temperature readings",
  request_queue: "Foreground work queued",
  host_in_use: "Waiting for an idle host",
  manual_resume: "Manual resume required",
  restart_delay: "Waiting to retry",
  starting: "Loading service",
  draining: "Releasing resources",
  concurrency: "All request slots are busy",
  priority: "Earlier requests first",
};
const reason = (k) => friendly[k] || k?.replaceAll("_", " ") || "";
const observations = new Map();
function logActivity(s) {
  for (const x of s.services) {
    const spec = s.catalog.services.find((row) => row.id === x.id);
    const summary = x.error || (!spec.enabled ? "Disabled" : x.state);
    if (!observations.has(x.id) && x.state === "cold" && !x.error) {
      observations.set(x.id, summary);
      continue;
    }
    if (observations.get(x.id) !== summary) {
      const row = node("div", "", "event");
      row.append(
        node("small", new Date().toLocaleTimeString()),
        node("strong", spec.name),
        node("span", reason(summary), "tag " + x.state),
      );
      $("history").prepend(row);
      observations.set(x.id, summary);
    }
  }
  for (const id of observations.keys())
    if (!s.services.some((x) => x.id === id)) observations.delete(id);
  while ($("history").children.length > 4) $("history").lastChild.remove();
  $("history").classList.toggle("quiet", !$("history").children.length);
}
function deviceLabel(id) {
  const i = snapshot.host?.gpus?.findIndex((g) => g.id === id);
  return i >= 0 ? "GPU " + i : shortId(id);
}
function protocolBadge(spec) {
  if (spec.operations.length) return "Custom API";
  return (
    {
      chat: "Chat",
      chat_responses: "Chat + Responses",
      embeddings: "Embeddings",
      speech: "Speech",
      detection: "Detection",
      comfy: "ComfyUI",
    }[spec.protocol] || "Chat"
  );
}

function render(s) {
  const canEdit = ["owner", "admin"].includes(s.role);
  $("personalPref").hidden = !s.session;
  if (s.session) $("upgradePref").hidden = true;
  $("personalTitle").textContent = s.username || "My account";
  $("systemPanel").hidden = s.role !== "owner" || !s.session;
  updateOperations(s, canEdit);
  $("grantPref").hidden = $("usagePref").hidden = !canEdit;
  $("accessPref").hidden = s.role !== "owner";
  $("resourcePref").hidden = !canEdit;
  for (const id of ["packages", "resources", "add", "newWorker", "importBtn"])
    $(id).hidden = !canEdit;

  renderIdle(s, canEdit);
  filterSettings();
  const specs = s.catalog.services;
  const enabled = specs.filter((x) => x.enabled);
  $("connection").textContent = "Gateway online";
  $("updated").textContent = "Updated " + new Date().toLocaleTimeString();
  monitor(s);
  logActivity(s);
  const nonIdleCount = specs.filter((x) => !x.idle).length;
  if (nonIdleCount < 3) $("serviceFilter").value = "";
  const filter = ($("serviceFilter").value || "").trim().toLowerCase();
  const key = JSON.stringify([
    s.role,
    s.catalog,
    s.services,
    s.capacity,
    s.workflow_names,
    filter,
  ]);
  if (previous !== key) {
    previous = key;
    $("mode").textContent = s.catalog.budget.live ? "Live" : "Simulated";
    $("capacity").textContent = s.reserved + " / " + s.capacity;
    $("slots").replaceChildren(
      ...Array.from({ length: s.capacity }, (_, i) =>
        node("i", "", i < s.reserved ? "used" : ""),
      ),
    );
    $("ready").textContent =
      s.services.filter((x) => x.state === "ready").length +
      " / " +
      enabled.length;
    $("models").textContent =
      enabled.reduce((n, x) => n + x.aliases.length, 0) + " model aliases";
    $("active").textContent = s.services.reduce((n, x) => n + x.active, 0);
    $("limit").textContent =
      s.services.reduce((n, x) => n + x.starts, 0) + " starts across services";
    $("revision").textContent = "Revision " + s.catalog.revision;
    $("serviceFilter").hidden = nonIdleCount < 3;
    const live = s.services.filter(
      (x) => x.state !== "cold" || x.active || x.error,
    );
    $("runningNow").replaceChildren(
      ...live.map((x) => {
        const line = node("div", "", "liveRow");
        line.append(
          pair(
            specs.find((spec) => spec.id === x.id).name,
            x.error
              ? reason(x.error)
              : x.devices.map(deviceLabel).join(", ") || "CPU",
          ),
          node("span", x.state, "tag " + x.state),
        );
        return line;
      }),
    );
    if (!live.length)
      $("runningNow").append(node("div", "No active workloads", "empty"));
    const idleRows = [];
    const rows = specs
      .map((spec) => {
        const state = s.services.find((x) => x.id === spec.id);
        if (
          !spec.idle &&
          filter &&
          !(
            spec.name.toLowerCase().includes(filter) ||
            spec.id.toLowerCase().includes(filter) ||
            spec.aliases.some((a) => a.toLowerCase().includes(filter)) ||
            protocolBadge(spec).toLowerCase().includes(filter)
          )
        ) {
          return null;
        }
        const row = node("div", "", "item");
        const label = node("div", "");
        label.append(
          node(
            "span",
            !spec.enabled
              ? spec.idle
                ? "Paused"
                : "disabled"
              : state.state === "cold" && state.pinned
                ? "Queued"
                : spec.idle && state.state === "cold"
                  ? "Standby"
                  : spec.idle && state.state === "ready"
                    ? "Running"
                    : state.state,
            "tag " + state.state,
          ),
          node(
            "small",
            reason(state.error) ||
              { mock: "Simulation", process: "Managed", http: "External" }[
                spec.backend
              ],
          ),
        );
        const actions = node("div", "", "actions");
        function control(action, title, disabled = false) {
          return button(
            title,
            async (e) => {
              const btn = e.currentTarget;
              btn.disabled = true;
              try {
                message();
                const result = await request(
                  "services/" + spec.id + "/" + action,
                  "POST",
                );
                if (result)
                  message(
                    spec.name +
                      " · " +
                      (result.synthetic
                        ? "Mock ready (synthetic)"
                        : result.ready
                          ? "Connected · readiness check passed"
                          : "Connection failed · check port and readiness path"),
                  );
                await refresh();
              } catch (e) {
                message(e.message);
              } finally {
                btn.disabled = disabled;
              }
            },
            disabled,
          );
        }
        if (spec.idle) {
          if (
            !spec.enabled ||
            (state.state === "error" && state.error !== "stop_failed")
          )
            actions.append(control("auto", "Resume"));
          if (spec.enabled || state.error === "stop_failed")
            actions.append(control("stop", "Pause"));
        } else {
          actions.append(button("API", () => exploreService(spec)));
          if (spec.enabled && spec.protocol === "comfy")
            actions.append(
              button(
                Object.hasOwn(s.workflow_names || {}, spec.id)
                  ? "Studio"
                  : "Video",
                () => exploreService(spec, true),
              ),
            );
          if (
            spec.enabled &&
            spec.aliases.length &&
            ["chat", "chat_responses"].includes(spec.protocol)
          )
            actions.append(button("Chat", () => openChat(spec.aliases[0])));
          if (!state.pinned)
            actions.append(
              control("start", "Start", state.state === "draining"),
            );
          if (state.pinned || !spec.enabled)
            actions.append(control("auto", "Auto"));
          if (spec.enabled) actions.append(control("stop", "Stop"));
          if (state.state === "ready")
            actions.append(control("drain", "Drain", state.active !== 0));
          actions.append(control("probe", "Test"));
        }
        if (s.role === "client")
          for (const b of [...actions.children])
            if (!["API", "Chat", "Video", "Studio"].includes(b.textContent))
              b.remove();
        if (s.role === "viewer") actions.replaceChildren();
        if (canEdit) actions.append(button("Edit", () => openForm(spec)));
        if (!spec.idle && actions.children.length > 3) {
          const more = node("details", "", "rowMore");
          const label = node("summary", "More");
          const extra = node("div", "", "extraActions");
          for (const b of [...actions.children]) {
            if (
              ![
                "API",
                "Chat",
                "Studio",
                "Video",
                state.pinned ? "Stop" : "Start",
                !spec.enabled ? "Auto" : "Resume",
              ].includes(b.textContent)
            )
              extra.append(b);
          }
          more.append(label, extra);
          more.open = expanded.has(spec.id);
          more.ontoggle = () => {
            if (more.isConnected) {
              if (more.open) expanded.add(spec.id);
              else expanded.delete(spec.id);
            }
          };
          extra.onclick = () => {
            more.open = false;
            expanded.delete(spec.id);
          };
          actions.append(more);
        }
        const r = spec.resources;
        const info = node("div", "");
        const titleRow = node("div", "", "serviceHead");
        titleRow.append(node("strong", spec.name));
        if (!spec.idle)
          titleRow.append(node("span", protocolBadge(spec), "protoBadge"));
        info.append(
          titleRow,
          node(
            "small",
            spec.idle
              ? (spec.idle.preemptible ? "Interruptible" : "Protected") +
                  " · " +
                  (spec.idle.whole_host
                    ? "Whole host"
                    : r.gpu_ids.map(deviceLabel).join(", ") ||
                      "Any eligible GPU")
              : spec.operations.length
                ? "/services/" +
                  spec.id +
                  "/ · " +
                  spec.operations.length +
                  " routes"
                : spec.protocol === "comfy"
                  ? Object.hasOwn(s.workflow_names || {}, spec.id)
                    ? s.workflow_names[spec.id]
                    : "ComfyUI · Wan video"
                  : spec.aliases.join(", "),
          ),
        );
        if (!spec.idle)
          info.append(
            node(
              "small",
              spec.operations.length
                ? spec.operations[0].method +
                    " /services/" +
                    spec.id +
                    spec.operations[0].path
                : spec.protocol === "comfy"
                  ? "POST /comfy/" + spec.id + "/prompt"
                  : spec.protocol === "embeddings"
                    ? "POST /v1/embeddings"
                    : spec.protocol === "speech"
                      ? "POST /v1/audio/speech"
                      : spec.protocol === "detection"
                        ? "POST /v1/detections"
                        : spec.protocol === "chat_responses"
                          ? "POST /v1/chat/completions · /v1/responses"
                          : "POST /v1/chat/completions",
              "routeHint",
            ),
          );
        const pills = [
          r.cpu_threads && r.cpu_threads + " CPU",
          r.ram_mib && fmtGib(r.ram_mib) + " RAM",
          r.gpu_count &&
            r.gpu_count +
              " × " +
              fmtGib(r.vram_mib) +
              (r.exclusive ? " excl." : " VRAM"),
        ].filter(Boolean);
        if (pills.length) {
          const chipBar = node("div", "", "metaChips");
          for (const text of pills)
            chipBar.append(node("span", text, "metaChip"));
          if (state.devices.length)
            chipBar.append(
              node(
                "span",
                state.devices.map(deviceLabel).join(", "),
                "metaChip activeChip",
              ),
            );
          info.append(chipBar);
        } else if (state.devices.length) {
          info.append(
            node(
              "small",
              "Assigned " + state.devices.map(deviceLabel).join(", "),
            ),
          );
        }
        if (spec.enabled && state.blocked_by)
          info.append(node("small", reason(state.blocked_by)));
        if (spec.idle) {
          const timing =
            state.idle_wait_ms != null
              ? "Starts in " + Math.ceil(state.idle_wait_ms / 1000) + " s"
              : spec.idle.delay_ms / 1000 + " s grace";
          row.append(
            info,
            label,
            pair(timing, state.starts + " starts"),
            actions,
          );
          idleRows.push(row);
          return null;
        }
        row.append(
          info,
          label,
          pair(state.active + " / " + spec.concurrency, "In flight"),
          pair(
            spec.slots + " slot" + (spec.slots === 1 ? "" : "s"),
            "Priority " + spec.priority,
          ),
          actions,
        );
        return row;
      })
      .filter(Boolean);
    $("jobs").replaceChildren(
      ...(idleRows.length
        ? idleRows
        : [
            node(
              "div",
              "No idle workloads configured. Automatic starts are off.",
              "empty",
            ),
          ]),
    );
    $("rows").replaceChildren(
      ...(rows.length
        ? rows
        : [
            node(
              "div",
              filter
                ? "No services match “" + filter + "”."
                : "Add a service to make its models discoverable.",
              "empty",
            ),
          ]),
    );
  }
  $("waiting").textContent = s.queue.length;
  $("longest").textContent = s.queue.length
    ? "Longest wait " + Math.max(...s.queue.map((x) => x.wait_ms)) + " ms"
    : "Queue clear";
  const queue = s.queue.map((t, i) => {
    const row = node("div", "", "item");
    row.append(
      pair(t.service, "Position " + (i + 1)),
      pair(t.wait_ms + " ms", "Wait time"),
      pair(reason(t.reason), "Queue status"),
    );
    return row;
  });
  $("tickets").replaceChildren(
    ...(queue.length
      ? queue
      : [node("div", "No requests waiting for capacity.", "empty")]),
  );
}
$("serviceFilter").oninput = () => {
  if (snapshot) render(snapshot);
};
async function refresh() {
  clearTimeout(timer);
  const id = ++generation;
  try {
    const data = await request("status");
    if (id !== generation) return;
    snapshot = data;
    $("login").hidden = true;
    $("lock").textContent = data.session ? "Sign out" : "Lock console";
    $("console").hidden = $("navigation").hidden = $("lock").hidden = false;
    render(snapshot);
  } catch (e) {
    if (id !== generation) return;
    if (snapshot && e.message === errors[401]) {
      location.reload();
      return;
    }
    if (!snapshot) {
      token = "";
      $("accessError").textContent = e.message;
      return;
    }
    $("connection").textContent = "Disconnected · last known state";
  }
  if (id === generation && token) timer = setTimeout(refresh, 1000);
}
$("access").onsubmit = async (e) => {
  e.preventDefault();
  token = $("secret").value.trim();
  $("secret").value = "";
  $("accessError").textContent = "";
  await refresh();
  if (snapshot?.role === "owner" && !snapshot.session) {
    const result = await request("setup").catch(() => null);
    $("upgradePref").hidden = !result?.available;
  }
};
$("lock").onclick = () => {
  if (snapshot?.session)
    void fetch("/admin/me", {
      method: "POST",
      headers: {
        Authorization: "Bearer " + token,
        "Content-Type": "application/json",
      },
      body: JSON.stringify({ action: "logout" }),
      keepalive: true,
    });
  token = "";
  generation++;
  clearTimeout(timer);
  resetTelemetryHistory();
  location.reload();
};
$("export").onclick = () => {
  const link = node("a", "");
  link.href = URL.createObjectURL(
    new Blob([JSON.stringify(snapshot.catalog, null, 2)], {
      type: "application/json",
    }),
  );
  link.download = "serveshiftai-catalog.json";
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 1000);
};
$("importBtn").onclick = () => {
  $("importFile").value = "";
  $("importFile").click();
};
$("importFile").onchange = async () => {
  const file = $("importFile").files[0];
  if (!file) return;
  try {
    const parsed = JSON.parse(await file.text());
    if (!Array.isArray(parsed.services))
      throw Error("Expected a ServeShiftAI catalog JSON with a services list.");
    const count = parsed.services.length;
    if (
      !confirm(
        "Replace current registry (revision " +
          snapshot.catalog.revision +
          ") with " +
          count +
          " service(s) from " +
          file.name +
          "?",
      )
    )
      return;
    const candidate = {
      revision: snapshot.catalog.revision,
      services: parsed.services,
      budget: parsed.budget || snapshot.catalog.budget,
    };
    await request("catalog", "PUT", candidate);
    message("Imported " + count + " service(s) from " + file.name + ".");
    await refresh();
  } catch (e) {
    message("Import failed: " + e.message);
  }
};

function updateHints() {
  $("ramHint").textContent = fmtGib($("ram").value);
  $("vramHint").textContent =
    Number($("count").value) > 0 ? fmtGib($("vram").value) : "CPU only";
  $("idleHint").textContent = fmtDuration(field("idle_ms").value);
  $("idHint").hidden =
    !!editing || idTouched || field("backend").value === "process";
  $("modelHint").hidden = !!editing || modelTouched;
  $("advSummary").textContent =
    "Priority " +
    field("priority").value +
    " · " +
    field("slots").value +
    " slot · " +
    fmtDuration(field("queue_ms").value) +
    " queue";
  for (const btn of $("ramPicks").querySelectorAll("button"))
    btn.classList.toggle("selected", btn.dataset.ram === $("ram").value);
  for (const btn of $("vramPicks").querySelectorAll("button"))
    btn.classList.toggle("selected", btn.dataset.vram === $("vram").value);
  for (const btn of $("idlePicks").querySelectorAll("button"))
    btn.classList.toggle(
      "selected",
      btn.dataset.idle === field("idle_ms").value,
    );
}

const PRESETS = {
  vllm: {
    iface: "chat_responses",
    backend: "http",
    name: "vLLM Assistant",
    id: "vllm",
    aliases: "chat-default",
    model: "chat-default",
    port: 8000,
    readiness: "/health",
    cpu: 4,
    ram: 8192,
    count: 1,
    vram: 8192,
    idle_ms: 60000,
    startup_ms: 60000,
  },
  ollama: {
    iface: "chat",
    backend: "http",
    name: "Ollama Local",
    id: "ollama",
    aliases: "llama3",
    model: "llama3",
    port: 11434,
    readiness: "/api/tags",
    cpu: 4,
    ram: 8192,
    count: 1,
    vram: 6144,
    idle_ms: 60000,
    startup_ms: 60000,
  },
  embeddings: {
    iface: "embeddings",
    backend: "http",
    name: "Embeddings",
    id: "embeddings",
    aliases: "e5-small",
    model: "multilingual-e5-small",
    port: 8081,
    readiness: "/health",
    cpu: 2,
    ram: 4096,
    count: 1,
    vram: 2048,
    idle_ms: 90000,
    startup_ms: 30000,
  },
  speech: {
    iface: "speech",
    backend: "http",
    name: "Speech TTS",
    id: "speech",
    aliases: "makham-tts",
    model: "makham-tts",
    port: 8082,
    readiness: "/health",
    cpu: 2,
    ram: 1024,
    count: 0,
    vram: 0,
    idle_ms: 60000,
    startup_ms: 30000,
  },
  detection: {
    iface: "detection",
    backend: "http",
    name: "Object Detector",
    id: "detector",
    aliases: "rtdetr-r18vd",
    model: "rtdetr-r18vd",
    port: 8083,
    readiness: "/health",
    cpu: 2,
    ram: 4096,
    count: 1,
    vram: 2048,
    idle_ms: 60000,
    startup_ms: 30000,
  },
  comfy: {
    iface: "comfy",
    backend: "http",
    name: "ComfyUI Studio",
    id: "comfy",
    aliases: "",
    model: "",
    port: 8188,
    readiness: "/api/system_stats",
    cpu: 6,
    ram: 16384,
    count: 1,
    vram: 12288,
    exclusive: true,
    concurrency: 1,
    idle_ms: 45000,
    startup_ms: 120000,
    queue_ms: 900000,
  },
  mock: {
    iface: "chat",
    backend: "mock",
    name: "Mock Assistant",
    id: "mock-chat",
    aliases: "mock-chat",
    model: "synthetic",
    port: 0,
    readiness: "/health",
    cpu: 0,
    ram: 0,
    count: 0,
    vram: 0,
    idle_ms: 15000,
    startup_ms: 10000,
  },
};

function applyPreset(name) {
  const p = PRESETS[name];
  if (!p) return;
  const maxGpus = Object.keys(draft.budget.gpus).length;
  const maxVram = Math.max(0, ...Object.values(draft.budget.gpus));
  const gpuCount = p.count;
  const exceeded =
    p.count > maxGpus ||
    p.vram > maxVram ||
    p.cpu > draft.budget.cpu_threads ||
    p.ram > draft.budget.ram_mib;
  $("presetNote").textContent = exceeded
    ? "This preset exceeds the current budget. Review CPU, RAM and GPU requirements before saving."
    : "";
  $("interface").value = p.iface;
  interfaceChanged(true);
  field("backend").value = p.backend;
  controller();
  field("name").value = p.name;
  let uniqueId = p.id;
  let suffix = 2;
  while (draft.services.some((s) => s.id === uniqueId))
    uniqueId = p.id + "-" + suffix++;
  field("id").value = uniqueId;
  idTouched = false;
  modelTouched = !!p.model;
  if (p.aliases !== undefined) {
    let alias = p.aliases;
    let number = 2;
    while (alias && draft.services.some((s) => s.aliases.includes(alias)))
      alias = p.aliases + "-" + number++;
    field("aliases").value = alias;
  }
  if (p.model !== undefined) field("model").value = p.model;
  field("port").value = p.port ? pickUnusedPort(p.port) : 0;
  field("readiness").value = p.readiness;
  field("idle_ms").value = p.idle_ms;
  field("startup_ms").value = p.startup_ms;
  field("queue_ms").value = p.queue_ms ?? 30000;
  field("concurrency").value = p.concurrency ?? 1;
  for (const device of $("devices").querySelectorAll("input"))
    device.checked = false;
  $("cpu").value = p.cpu;
  $("ram").value = p.ram;
  $("count").value = gpuCount;
  $("vram").value = p.vram;
  $("exclusive").checked = !!p.exclusive;
  gpuFields();
  apiFields();
  updateHints();
  for (const btn of $("presetButtons").querySelectorAll("button"))
    btn.classList.toggle("selected", btn.dataset.preset === name);
}
$("presetButtons").onclick = (e) => {
  const btn = e.target.closest("button[data-preset]");
  if (btn) applyPreset(btn.dataset.preset);
};
$("ramPicks").onclick = (e) => {
  const btn = e.target.closest("button[data-ram]");
  if (!btn) return;
  $("ram").value = Number(btn.dataset.ram);
  updateHints();
};
$("vramPicks").onclick = (e) => {
  const btn = e.target.closest("button[data-vram]");
  if (!btn) return;
  if (Number($("count").value) === 0) {
    $("count").value = 1;
    gpuFields();
  }
  $("vram").value = Number(btn.dataset.vram);
  updateHints();
};
$("idlePicks").onclick = (e) => {
  const btn = e.target.closest("button[data-idle]");
  if (!btn) return;
  field("idle_ms").value = Number(btn.dataset.idle);
  updateHints();
};
field("name").oninput = () => {
  if (!editing && !idTouched && field("backend").value !== "process") {
    field("id").value = slugify(field("name").value);
    apiFields();
  }
};
field("id").oninput = () => {
  idTouched = true;
  apiFields();
};
field("aliases").oninput = () => {
  if (!editing && !modelTouched) {
    const first = field("aliases")
      .value.split(",")
      .map((x) => x.trim())
      .find(Boolean);
    if (first) field("model").value = first;
  }
};
field("model").oninput = () => {
  modelTouched = true;
  updateHints();
};
for (const el of [
  $("ram"),
  $("vram"),
  field("idle_ms"),
  field("priority"),
  field("slots"),
  field("queue_ms"),
]) {
  el.addEventListener("input", updateHints);
  el.addEventListener("change", updateHints);
}

function controller() {
  const kind = field("backend").value;
  const port = field("port");
  $("profiles").hidden = kind !== "process";
  field("id").readOnly = !!editing || kind === "process";
  port.readOnly = kind === "process";
  $("profile").disabled = kind !== "process" || !!editing;
  if (kind === "process") {
    const id = editing || $("profile").value;
    field("id").value = id;
    port.value = snapshot.profiles[id] || 0;
    $("profile").value = id;
    if (!editing && !field("name").value.trim() && id) field("name").value = id;
  }
  const idle = $("interface").value === "idle";
  const thermal = idle && kind === "process";
  $("preemptible").disabled = thermal && snapshot.command_ids?.includes(field("id").value);
  if ($("preemptible").disabled) $("preemptible").checked = true;
  for (const id of ["cutoffField", "cooldownField", "thermalNote"]) $(id).hidden = !thermal;
  $("cutoff").disabled = $("cooldown").disabled = !thermal;
  port.disabled = kind === "mock" || idle;
  port.parentElement.hidden = idle;
  $("idlePicks").hidden = idle;
  for (const key of [
    "readiness",
    "idle_ms",
    "concurrency",
    "priority",
    "queue_ms",
  ])
    field(key).parentElement.hidden = idle;
  port.min = port.disabled ? 0 : 1024;
  if (port.disabled) port.value = 0;
  else if (kind === "http" && Number(port.value) === 0) {
    const defaultPorts = {
      chat: 8000,
      chat_responses: 8000,
      embeddings: 8081,
      speech: 8082,
      detection: 8083,
      comfy: 8188,
      custom: 8080,
    };
    port.value = pickUnusedPort(defaultPorts[$("interface").value] || 8080);
  }
  $("hint").textContent = {
    mock: "Synthetic replies for testing. No engine or GPU required.",
    http: "An existing HTTP server on 127.0.0.1. Draining releases the reservation only.",
    process:
      "Select an approved server profile. Owners can manage idle commands in Settings.",
  }[kind];
  updateHints();
}
function openForm(service) {
  message();
  draft = structuredClone(snapshot.catalog);
  editing = service?.id;
  idTouched = !!editing;
  modelTouched = !!editing;
  form.reset();
  $("presetNote").textContent = "";
  $("presetBar").hidden = !!editing;
  for (const btn of $("presetButtons").querySelectorAll("button"))
    btn.classList.remove("selected");
  $("advancedSettings").open = false;
  $("manual").open = false;
  $("idleDelay").value = service?.idle ? service.idle.delay_ms / 1000 : 60;
  $("restartDelay").value = (service?.idle?.restart_ms || 0) / 1000;
  $("wholeHost").checked = !!service?.idle?.whole_host;
  $("cutoff").value = service?.idle?.thermal?.cutoff_c ?? 80;
  $("cooldown").value = service?.idle?.thermal?.cooldown_s ?? 1800;
  $("preemptible").checked = !!service?.idle?.preemptible;
  $("specError").textContent = "";
  $("interface").value = service?.idle
    ? "idle"
    : service?.operations.length
      ? "custom"
      : (service?.protocol ?? "chat");
  displayRoutes(service?.operations || []);
  const r = service?.resources || {};
  for (const [id, key, max] of [
    ["cpu", "cpu_threads", draft.budget.cpu_threads],
    ["ram", "ram_mib", draft.budget.ram_mib],
    ["count", "gpu_count", Object.keys(draft.budget.gpus).length],
    ["vram", "vram_mib", Math.max(0, ...Object.values(draft.budget.gpus))],
  ]) {
    $(id).value = r[key] || 0;
    $(id).max = max;
  }
  $("exclusive").checked = !!r.exclusive;
  $("devices").replaceChildren(
    ...Object.entries(draft.budget.gpus).map(([id, mb]) =>
      choice(
        deviceName(id) + " · " + fmtGib(mb),
        id,
        r.gpu_ids?.includes(id) || false,
      ),
    ),
  );
  gpuFields();
  const defaults = {
    id: "",
    name: "",
    aliases: [],
    model: "",
    backend: "mock",
    port: 0,
    readiness: "/health",
    slots: 1,
    priority: 2,
    concurrency: 1,
    queue_ms: 30000,
    startup_ms: 30000,
    idle_ms: 60000,
    stop_ms: 5000,
    enabled: true,
  };
  for (const [name, value] of Object.entries(service || defaults)) {
    if (!field(name)) continue;
    if (name === "enabled") field(name).checked = value;
    else field(name).value = Array.isArray(value) ? value.join(", ") : value;
  }
  field("slots").max = snapshot.capacity;
  field("id").readOnly = !!editing;
  $("editTitle").textContent = editing ? "Edit service" : "Add service";
  $("remove").hidden = !editing;
  $("editError").textContent = "";
  interfaceChanged(false);
  updateHints();
  editor.showModal();
  editor.querySelector(".formbody").scrollTop = 0;
}
$("add").onclick = () => openForm();
$("newWorker").onclick = () => {
  openForm();
  $("presetBar").hidden = true;
  $("interface").value = "idle";
  interfaceChanged(true);
  $("preemptible").checked = true;
  $("editTitle").textContent = "Add idle workload";
};
$("cancel").onclick = () => editor.close();
async function commit(candidate) {
  $("save").disabled = $("remove").disabled = true;
  try {
    await request("catalog", "PUT", candidate);
    editor.close();
    await refresh();
  } catch (e) {
    $("editError").textContent = e.message;
  } finally {
    $("save").disabled = $("remove").disabled = false;
  }
}
$("remove").onclick = () => {
  if (confirm("Remove " + editing + " and its aliases from this registry?")) {
    commit({
      ...draft,
      services: draft.services.filter((x) => x.id !== editing),
    });
  }
};
form.onsubmit = (e) => {
  e.preventDefault();
  const spec = {};
  for (const el of form.elements) {
    if (!el.name) continue;
    if (el.name === "enabled") spec.enabled = el.checked;
    else if (el.name === "aliases")
      spec.aliases = el.value
        .split(",")
        .map((x) => x.trim())
        .filter(Boolean);
    else if (el.type === "number" || el.name === "priority")
      spec[el.name] = Number(el.value);
    else spec[el.name] = el.value.trim();
  }
  const custom = $("interface").value === "custom";
  spec.protocol =
    custom || $("interface").value === "idle" ? "chat" : $("interface").value;
  if (spec.protocol === "comfy") {
    spec.aliases = [];
    spec.model = "";
    spec.concurrency = 1;
  }
  spec.operations = custom ? selected("routes").map((i) => routes[i]) : [];
  if (custom) {
    spec.aliases = [];
    spec.model = "";
    if (!spec.operations.length) {
      $("editError").textContent = "Preview and select at least one operation.";
      return;
    }
  }
  if ($("interface").value === "idle") {
    spec.idle = {
      delay_ms: Math.round(1000 * Number($("idleDelay").value)),
      restart_ms: Math.round(1000 * Number($("restartDelay").value)),
      whole_host: $("wholeHost").checked,
      preemptible: $("preemptible").checked,
    };
    if (spec.backend === "process")
      spec.idle.thermal = {cutoff_c: Number($("cutoff").value), cooldown_s: Number($("cooldown").value)};
    if (spec.idle.restart_ms > 0 && spec.idle.restart_ms < 1000) {
      $("editError").textContent =
        "Use zero or at least one second for the retry delay.";
      return;
    }
    spec.model = "";
    spec.aliases = [];
    spec.priority = 0;
    spec.port = 0;
    if (
      spec.backend === "process" &&
      (!draft.budget.live ||
        !Number($("count").value) ||
        !$("exclusive").checked)
    ) {
      $("editError").textContent =
        "Workers require live admission and at least one exclusive GPU.";
      return;
    }
  }
  const count = Number($("count").value);
  spec.resources = {
    cpu_threads: Number($("cpu").value),
    ram_mib: Number($("ram").value),
    gpu_count: count,
    vram_mib: count ? Number($("vram").value) : 0,
    gpu_ids: count ? selected("devices") : [],
    exclusive: count > 0 && $("exclusive").checked,
  };
  if (
    count &&
    Object.entries(draft.budget.gpus).filter(
      ([id, mb]) =>
        (!spec.resources.gpu_ids.length ||
          spec.resources.gpu_ids.includes(id)) &&
        mb >= spec.resources.vram_mib,
    ).length < count
  ) {
    $("editError").textContent =
      "Too few eligible GPUs with enough VRAM. Check Resources.";
    return;
  }
  const services = editing
    ? draft.services.map((x) => (x.id === editing ? spec : x))
    : [...draft.services, spec];
  commit({ ...draft, services });
};
navigate();

const shortId = (id) => (id.length > 16 ? id.slice(0, 12) + "…" : id);
function deviceName(id) {
  const gpu = snapshot.host?.gpus?.find((g) => g.id === id);
  return gpu ? gpu.name + " · " + shortId(id) : id;
}
function monitor({ host: h, free: f }) {
  const meters = $("meters");
  const allocations = $("allocations");
  const gib = (mb) => (mb / 1024).toFixed(1) + " GiB";
  const amounts = Object.entries(f.gpus).map(
    ([id, mb]) => deviceLabel(id) + " " + gib(mb),
  );
  $("free").textContent = [
    f.live ? "Available to schedule" : "Simulation remaining",
    f.cpu_threads + " threads",
    gib(f.ram_mib) + " RAM",
    ...amounts,
  ].join("  ·  ");
  $("sample").textContent = h
    ? "Sampled " + new Date(h.sampled_ms).toLocaleTimeString()
    : "Sampling…";
  if (!h) {
    meters.replaceChildren();
    allocations.replaceChildren();
    return;
  }
  recordTelemetry(h);
  function hostCard(
    title,
    value,
    percent,
    ringLabel,
    subtitle,
    detail,
    series,
    secondary,
  ) {
    const card = node("div", "", "gaugeCard");
    const line = node("div", "", "capline");
    line.append(node("strong", title), node("b", value));
    const bar = node("progress", "");
    bar.max = 100;
    bar.value = percent;
    bar.setAttribute("aria-label", title);
    const visual = node("div", "", "gpuVisual");
    visual.append(ringGauge(percent, Math.round(percent) + "%", ringLabel));
    const stats = node("div", "", "gpuStats");
    stats.append(node("strong", subtitle), node("small", detail));
    visual.append(stats);
    card.append(
      line,
      bar,
      visual,
      sparkline(series, secondary, title + " history"),
    );
    return card;
  }
  const ram = h.ram_total_mib - h.ram_available_mib;
  const ramPct = h.ram_total_mib ? (100 * ram) / h.ram_total_mib : 0;
  const cards = [
    hostCard(
      "CPU",
      Math.round(h.cpu_percent) + "% load",
      h.cpu_percent,
      "CPU",
      h.threads + " logical threads",
      Math.max(0, Math.round(100 - h.cpu_percent)) + "% idle headroom",
      telemetryHistory.cpu,
    ),
    hostCard(
      "RAM",
      gib(ram) + " used",
      ramPct,
      "RAM",
      gib(ram) + " / " + gib(h.ram_total_mib),
      gib(h.ram_available_mib) + " available",
      telemetryHistory.ram,
    ),
  ];
  const metric = (x, unit) => (x == null ? "—" : Math.round(x) + unit);
  for (const [i, g] of (h.gpus || []).entries()) {
    const usedMb = Math.max(0, g.total_mib - g.free_mib);
    const vramPct = g.total_mib ? (100 * usedMb) / g.total_mib : 0;
    const hist = telemetryHistory.gpus.get(g.id) || {
      util: [g.utilization ?? 0],
      vram: [vramPct],
    };
    const card = node("div", "", "gaugeCard gpuCard");
    card.title = g.id;
    const top = node("div", "", "capline");
    top.append(
      node("strong", "GPU " + i),
      node("b", metric(g.utilization, "%") + " load"),
    );
    const bar = node("progress", "");
    bar.max = 100;
    bar.value = g.utilization ?? 0;
    bar.setAttribute("aria-label", "GPU " + i);
    const visual = node("div", "", "gpuVisual");
    visual.append(ringGauge(vramPct, Math.round(vramPct) + "%", "VRAM"));
    const stats = node("div", "", "gpuStats");
    stats.append(
      node("small", g.name.replace(/^NVIDIA (GeForce )?/, "")),
      node("strong", gib(usedMb) + " / " + gib(g.total_mib)),
    );
    const pills = node("div", "", "sensorPills");
    pills.append(
      node("span", metric(g.temperature, " °C"), "sensorPill"),
      node("span", metric(g.watts, " W"), "sensorPill"),
      node("span", "Fan " + metric(g.fan, "%"), "sensorPill"),
    );
    stats.append(pills);
    visual.append(stats);
    card.title = g.id;
    const owners = snapshot.services
      .filter((x) => x.devices.includes(g.id))
      .map((x) => snapshot.catalog.services.find((y) => y.id === x.id).name);
    const status = owners.length
      ? owners.join(", ")
      : g.compute_mib > 256
        ? "External compute"
        : g.compute_mib == null
          ? "Compute data unavailable"
          : "No reservations";
    card.append(
      top,
      bar,
      visual,
      sparkline(hist.util, hist.vram, "GPU " + i + " utilization and VRAM"),
      node(
        "div",
        status === "No reservations" ? "" : status,
        "assignment" + (owners.length ? " assigned" : ""),
      ),
    );
    cards.push(card);
  }
  if (!h.gpus?.length) cards.push(pair("NVIDIA GPU", "Telemetry unavailable"));
  meters.replaceChildren(...cards);
  const map = allocationMap(snapshot);
  allocations.replaceChildren(...(map ? [map] : []));
}
function choice(title, value, checked) {
  const label = node("label", "", "check");
  const input = node("input", "");
  input.type = "checkbox";
  input.value = value;
  input.checked = checked;
  label.append(input, title);
  return label;
}
const selected = (id) =>
  Array.from($(id).querySelectorAll("input:checked"), (x) => x.value);
let routes = [];
function displayRoutes(items) {
  routes = items;
  $("routes").replaceChildren(
    ...items.map((r, i) => {
      const label = choice(r.method + " " + r.path + " → " + r.status, i, true);
      const box = node("details", "");
      box.append(
        node("summary", "Sample response"),
        node("pre", JSON.stringify(r.example, null, 2)),
      );
      const row = node("div", "");
      row.append(label, box);
      if (r.input?.auth?.length)
        row.append(
          node(
            "small",
            "Upstream auth · " +
              r.input.auth.map((a) => a.name || a.kind).join(" or "),
          ),
        );
      return row;
    }),
  );
}
function interfaceChanged(reset) {
  const idle = $("interface").value === "idle";
  if (reset) {
    field("enabled").checked = !idle;
    if ($("interface").value === "comfy") {
      field("readiness").value = "/api/system_stats";
      field("concurrency").value = 1;
      field("startup_ms").value = 120000;
    } else if (field("readiness").value === "/api/system_stats")
      field("readiness").value = "/health";
    if (idle) {
      $("exclusive").checked = true;
      $("count").value = Math.min(1, Number($("count").max));
      gpuFields();
    }
  }
  $("idleSettings").hidden = $("idleSettings").disabled = !idle;
  $("enableLabel").textContent = idle
    ? "Enable automatic starts"
    : "Enabled for inference";
  $("profile").replaceChildren(
    ...Object.entries(snapshot.profiles)
      .filter(
        ([id, port]) =>
          (idle ? port === 0 : port !== 0) &&
          (editing ? id === editing : !draft.services.some((x) => x.id === id)),
      )
      .map(([id, port]) => new Option(port ? id + " · " + port : id, id)),
  );
  const backend = field("backend");
  backend.querySelector('[value="http"]').disabled = idle;
  backend.querySelector('[value="process"]').disabled =
    !$("profile").options.length;
  const native = [
    "comfy",
    "chat_responses",
    "embeddings",
    "speech",
    "detection",
  ].includes($("interface").value);
  backend.querySelector('[value="mock"]').disabled = native;
  if (backend.selectedOptions[0]?.disabled)
    backend.value = native ? "http" : "mock";
  field("concurrency").readOnly = $("interface").value === "comfy";
  controller();
  apiFields();
}
function apiFields() {
  const custom = $("interface").value === "custom";
  $("custom").hidden = !custom;
  for (const k of ["aliases", "model"])
    field(k).disabled = field(k).parentElement.hidden = [
      "idle",
      "custom",
      "comfy",
    ].includes($("interface").value);
  $("prefix").textContent = "/services/" + (field("id").value || "{service}");
}
function gpuFields() {
  const enabled = Number($("count").value) > 0;
  $("affinity").hidden = $("vram").disabled = $("vramPicks").hidden = !enabled;
  if (enabled && !Number($("vram").value)) $("vram").value = 1024;
  updateHints();
}
$("count").oninput = gpuFields;
$("interface").onchange = () => interfaceChanged(true);
$("profile").onchange = () => {
  controller();
  apiFields();
};
field("backend").onchange = $("profile").onchange;
$("upload").onchange = async () => {
  const file = $("upload").files[0];
  if (!file) return;
  displayRoutes([]);
  $("document").value = "";
  if (file.size > 524288) {
    $("specError").textContent = "File exceeds 512 KiB.";
    return;
  }
  $("document").value = await file.text();
  $("preview").click();
};
$("document").oninput = () => displayRoutes([]);
$("preview").onclick = async () => {
  const source = $("document").value;
  $("specError").textContent = "";
  displayRoutes([]);
  try {
    const items = await request("openapi", "POST", source);
    if (source === $("document").value) displayRoutes(items);
  } catch {
    $("specError").textContent =
      "Could not import. Check the spec version, 512 KiB limit, paths and 2xx responses.";
  }
};
$("addRoute").onclick = async () => {
  const path = $("routePath").value.trim();
  const method = $("routeMethod").value.toLowerCase();
  const status = $("routeStatus").value.trim();
  $("specError").textContent = "";
  const original = routes;
  try {
    const example = JSON.parse($("routeExample").value);
    const response = {
      description: "Manual route",
      content: { "application/json": { example } },
    };
    const spec = {
      openapi: "3.0.3",
      paths: { [path]: { [method]: { responses: { [status]: response } } } },
    };
    const [route] = await request("openapi", "POST", JSON.stringify(spec));
    if (original !== routes) return;
    const chosen = selected("routes").map((i) => routes[i]);
    displayRoutes([
      ...chosen.filter((r) => r.path !== path || r.method !== route.method),
      route,
    ]);
    $("manual").open = false;
    $("routePath").value = "";
  } catch {
    $("specError").textContent =
      "Check the path, numeric 2xx status and sample JSON.";
  }
};
function cardRow(id = "", mb = 8192) {
  const row = node("div", "", "cardrow");
  const name = node("label", "GPU ID"),
    size = node("label", "VRAM (MiB)");
  const key = node("input", ""),
    amount = node("input", "");
  key.value = id;
  key.required = true;
  key.maxLength = 128;
  amount.type = "number";
  amount.value = mb;
  amount.min = 1;
  amount.required = true;
  name.append(key);
  size.append(amount);
  row.append(
    name,
    size,
    button("Remove", () => row.remove()),
  );
  $("cards").append(row);
}
function setLimits(b) {
  $("threads").value = b.cpu_threads;
  $("memory").value = b.ram_mib;
  $("live").checked = b.live;
  $("cards").replaceChildren();
  for (const [id, mb] of Object.entries(b.gpus)) cardRow(id, mb);
}
$("resources").onclick = () => {
  draft = structuredClone(snapshot.catalog);
  setLimits(draft.budget);
  $("budgetError").textContent = "";
  $("detect").disabled = !snapshot.host;
  $("limits").showModal();
};
$("closeLimits").onclick = () => $("limits").close();
$("addCard").onclick = () => cardRow();
$("detect").onclick = () => {
  const h = snapshot.host;
  if (!h) return;
  setLimits({
    live: true,
    cpu_threads: h.threads,
    ram_mib: Math.max(1, h.ram_total_mib - 512),
    gpus: Object.fromEntries(
      (h.gpus || []).map((g) => [g.id, Math.max(1, g.total_mib - 512)]),
    ),
  });
  $("budgetError").textContent = h.gpus?.length
    ? ""
    : "No NVIDIA devices detected. Saving will set a CPU-only budget.";
};
$("budgetForm").onsubmit = async (e) => {
  e.preventDefault();
  const cards = Array.from($("cards").children, (row) => {
    const [id, amount] = row.querySelectorAll("input");
    return [id.value.trim(), Number(amount.value)];
  });
  const gpus = Object.fromEntries(cards);
  if (Object.keys(gpus).length !== cards.length) {
    $("budgetError").textContent = "GPU IDs must be unique.";
    return;
  }
  const budget = {
    live: $("live").checked,
    cpu_threads: Number($("threads").value),
    ram_mib: Number($("memory").value),
    gpus,
  };
  try {
    await request("catalog", "PUT", { ...draft, budget });
    $("limits").close();
    await refresh();
  } catch (err) {
    $("budgetError").textContent = err.message;
  }
};

// Only signed-in accounts can use the dashboard session for inference.
function inferenceAuth(key) {
  return snapshot?.session && key === token
    ? "Session " + token
    : "Bearer " + key;
}
let chatModel, chatRequest;
function openChat(model) {
  chatModel = model;
  $("clientKey").disabled = snapshot.session;
  $("clientKey").closest("label").hidden = snapshot.session;
  $("chatTitle").textContent = "Chat · " + model;
  $("answer").textContent = $("chatTime").textContent = "";
  $("tryChat").showModal();
}
$("closeChat").onclick = () => {
  resetChat();
  $("tryChat").close();
};
$("tryChat").oncancel = resetChat;
function resetChat() {
  chatRequest?.abort();
  $("chatForm").reset();
  $("answer").textContent = "";
}
$("chatForm").onsubmit = async (event) => {
  event.preventDefault();
  const key = snapshot.session ? token : $("clientKey").value.trim();
  if (!snapshot.session && key === token) {
    $("answer").textContent = "Use the separate inference token.";
    return;
  }
  const request = new AbortController();
  chatRequest = request;
  const start = performance.now();
  $("sendChat").disabled = true;
  $("answer").textContent = "Waiting for the model…";
  const updateTime = () => {
    $("chatTime").textContent =
      ((performance.now() - start) / 1000).toFixed(1) + " s";
  };
  const clock = setInterval(updateTime, 200);
  try {
    const reply = await fetch("/v1/chat/completions", {
      method: "POST",
      headers: {
        Authorization: inferenceAuth(key),
        "Content-Type": "application/json",
      },
      signal: request.signal,
      body: JSON.stringify({
        model: chatModel,
        max_tokens: 768,
        messages: [{ role: "user", content: $("prompt").value }],
      }),
    });
    if (!reply.ok)
      throw Error(
        reply.status === 401
          ? "Check the inference token."
          : "Chat failed (HTTP " + reply.status + "). Check service status.",
      );
    const data = await reply.json();
    $("answer").textContent =
      data.choices?.[0]?.message?.content || "The model returned no text.";
  } catch (e) {
    if (!request.signal.aborted) $("answer").textContent = e.message;
  } finally {
    clearInterval(clock);
    updateTime();
    $("sendChat").disabled = false;
  }
};

function packageLimits(service, state) {
  const budget = state.catalog.budget;
  const r = service.resources;
  const reasons = [];
  if (service.slots > state.capacity) reasons.push("slots");
  if (r.cpu_threads > budget.cpu_threads) reasons.push("CPU");
  if (r.ram_mib > budget.ram_mib) reasons.push("RAM");
  const eligible = Object.entries(budget.gpus).filter(
    ([id, mb]) =>
      (!r.gpu_ids?.length || r.gpu_ids.includes(id)) && mb >= r.vram_mib,
  );
  if (eligible.length < r.gpu_count)
    reasons.push("GPU count, affinity or VRAM");
  return reasons;
}

// Owner-managed credentials and operator-approved packages.
{
  const dialog = $("management"),
    roles = ["client", "viewer", "operator", "admin"];
  let mode,
    busy = false;
  for (const role of roles) $("personRole").add(new Option(role, role));
  function clearIssued() {
    $("issued").hidden = true;
    $("issuedSecret").value = "";
  }
  dialog.onclose = () => {
    clearIssued();
    $("manageRows").replaceChildren();
  };
  dialog.oncancel = clearIssued;
  $("manageClose").onclick = () => {
    clearIssued();
    dialog.close();
  };
  $("hideIssued").onclick = clearIssued;
  $("copyIssued").onclick = async () => {
    const input = $("issuedSecret");
    input.select();
    try {
      await navigator.clipboard.writeText(input.value);
      $("manageStatus").textContent = "Key copied.";
    } catch {
      $("manageStatus").textContent = "Copy the selected key manually.";
    }
  };
  $("librarySearch").oninput = () => {
    const query = $("librarySearch").value.trim().toLowerCase();
    const items = $("manageRows").querySelectorAll("[data-search]");
    for (const item of items)
      item.hidden = !item.dataset.search.includes(query);
    $("libraryEmpty").hidden =
      !items.length || Array.from(items).some((item) => !item.hidden);
  };
  async function loadManagement(path, body) {
    if (busy) return;
    busy = true;
    if (path) clearIssued();
    const view = mode;
    $("manageStatus").textContent = path?.startsWith("packages/")
      ? "Installing and verifying model files…"
      : "Loading…";
    $("manageRows").inert = true;
    try {
      const result = path ? await request(path, "POST", body) : null;
      if (result?.secret && dialog.open && view === mode) {
        $("issuedSecret").value = result.secret;
        $("issued").querySelector("strong").textContent =
          "Key " +
          result.id.slice(0, 10) +
          " · Save now. It will only appear once.";
        $("issued").hidden = false;
        $("issuedSecret").select();
      }
      const data = await request(view);
      if (!dialog.open || view !== mode) return;
      const rows = $("manageRows");
      rows.replaceChildren();
      if (view === "usage") {
        if (!data.length)
          rows.append(node("p", "No requests from named accounts yet."));
        for (const item of data) {
          const row = node("section", "");
          const bar = node("progress", "");
          bar.max = data[0].month;
          bar.value = item.month;
          bar.setAttribute("aria-label", item.name + " · " + item.service);
          row.append(
            pair(item.name, item.service),
            pair(
              item.month.toLocaleString() + " in 30 days",
              item.today.toLocaleString() + " today",
            ),
            bar,
          );
          rows.append(row);
        }
      } else if (view === "packages") {
        $("librarySearch").hidden = !data.length;
        if (!data.length)
          rows.append(
            node(
              "p",
              "No packages configured. Start the daemon with --packages and a reviewed manifest.",
            ),
          );
        for (const { service: s, bytes, registered } of data) {
          const row = node("section", "");
          const r = s.resources;
          const limits = packageLimits(s, snapshot);
          row.dataset.search = [s.id, s.model, s.protocol, s.name, ...s.aliases]
            .join(" ")
            .toLowerCase();
          row.append(
            node(
              "strong",
              limits.length
                ? "Exceeds budget · " + limits.join(", ")
                : "Fits configured budget",
            ),
            pair(
              s.name,
              [
                s.id,
                s.protocol,
                s.backend,
                bytes
                  ? (bytes / 1048576).toFixed(1) + " MiB download or copy"
                  : "Service only",
              ].join(" · "),
            ),
            node(
              "small",
              r.cpu_threads +
                " CPU threads · " +
                r.ram_mib +
                " MiB RAM · " +
                r.gpu_count +
                " GPU × " +
                r.vram_mib +
                " MiB VRAM",
            ),
            button(
              registered ? "Registered" : "Install",
              () => loadManagement("packages/" + encodeURIComponent(s.id)),
              registered || limits.length > 0,
            ),
          );
          rows.append(row);
        }
        if (path) void refresh();
        $("librarySearch").oninput();
      } else if (view === "grants") {
        for (const u of data.users.filter(
          (u) => !["admin", "owner"].includes(u.role),
        )) {
          const row = node("section", "");
          row.append(pair(u.name, u.role));
          const all = node("input", "");
          all.type = "checkbox";
          all.checked = u.services == null;
          const label = node(
            "label",
            "All current and future services",
            "check",
          );
          label.prepend(all);
          row.append(label);
          const grid = node("div", "", "grantGrid");
          const boxes = snapshot.catalog.services.map((s) => {
            const input = node("input", "");
            input.type = "checkbox";
            input.value = s.id;
            input.checked = u.services?.includes(s.id) ?? true;
            const l = node("label", s.name, "check");
            l.prepend(input);
            grid.append(l);
            return input;
          });
          all.onchange = () => {
            grid.hidden = all.checked;
          };
          all.onchange();
          row.append(
            grid,
            button("Save access", () =>
              loadManagement("grants", {
                action: all.checked ? "all" : "limit",
                name: u.name,
                services: boxes.filter((b) => b.checked).map((b) => b.value),
              }),
            ),
          );
          rows.append(row);
        }
        if (!rows.children.length)
          rows.append(node("p", "No restricted accounts yet."));
      } else {
        for (const u of data.users) {
          const row = node("section", "");
          if (u.role === "owner" && snapshot.session) {
            row.append(
              pair(
                u.name,
                "Installation admin · Manage your credentials in Security & API keys",
              ),
            );
            rows.append(row);
            continue;
          }
          const controls = node("div", "", "actions"),
            sel = node("select", "");
          sel.setAttribute("aria-label", "Role for " + u.name);
          for (const role of roles)
            sel.add(new Option(role, role, false, u.role === role));
          const update = (role, enabled) =>
            loadManagement("accounts", {
              action: "update",
              name: u.name,
              role,
              enabled,
            });
          controls.append(
            sel,
            button("Save role", () => update(sel.value, u.enabled)),
            button(u.enabled ? "Disable" : "Enable", () =>
              update(u.role, !u.enabled),
            ),
          );
          if (u.role === "owner") controls.replaceChildren();
          if (u.role !== "viewer" && u.role !== "owner")
            controls.append(
              button(
                "Issue API key",
                () =>
                  loadManagement("accounts", {
                    action: "issue",
                    name: u.name,
                    scope: "api",
                  }),
                !u.enabled,
              ),
            );
          if (u.role !== "owner")
            controls.append(
              button("Delete", () => {
                if (confirm("Delete " + u.name + " and revoke all keys?"))
                  loadManagement("accounts", {
                    action: "delete",
                    name: u.name,
                  });
              }),
            );
          row.append(
            pair(u.name, u.role + " · " + (u.enabled ? "Active" : "Disabled")),
            controls,
          );
          for (const k of data.keys.filter((k) => k.owner === u.name)) {
            const line = node("div", "", "actions");
            line.append(
              node(
                "small",
                k.scope +
                  " · " +
                  k.id.slice(0, 10) +
                  " · " +
                  new Date(k.issued * 1000).toLocaleString(),
              ),
              button("Revoke", () => {
                if (confirm("Revoke this " + k.scope + " key?"))
                  loadManagement("accounts", { action: "revoke", name: k.id });
              }),
            );
            row.append(line);
          }
          const setup = node("details", "", "resetUser");
          setup.append(
            node(
              "summary",
              u.has_password ? "Reset sign-in methods" : "Set password",
            ),
          );
          const pw = node("input", "");
          pw.type = "password";
          pw.autocomplete = "new-password";
          pw.placeholder = "At least 12 characters";
          setup.append(
            pw,
            button(
              "Save password",
              () => {
                if (pw.value.length < 12) {
                  $("manageStatus").textContent = "Use at least 12 characters.";
                  return;
                }
                if (
                  !u.has_password ||
                  confirm(
                    "Reset password, remove passkey and 2FA and sign out all sessions? Existing API keys stay active.",
                  )
                )
                  loadManagement("accounts", {
                    action: "password",
                    name: u.name,
                    password: pw.value,
                  });
                pw.value = "";
              },
              !u.enabled,
            ),
          );
          row.append(setup);
          rows.append(row);
        }
        if (!data.users.length)
          rows.append(node("p", "Create your first user, then issue a key."));
      }
      $("manageStatus").textContent = path
        ? view === "packages"
          ? "Installed. Open Services to start or test."
          : "Access updated."
        : "";
      if (body?.action === "create") $("personName").value = "";
    } catch (e) {
      $("manageStatus").textContent =
        view === "accounts" && e.message === errors[422]
          ? "Check the username, role and key scope. Names must be unique."
          : e.message;
    } finally {
      busy = false;
      $("manageRows").inert = false;
      if (dialog.open && view !== mode) loadManagement();
    }
  }
  $("createPerson").onsubmit = (e) => {
    e.preventDefault();
    loadManagement("accounts", {
      action: "create",
      name: $("personName").value,
      role: $("personRole").value,
    });
  };
  for (const tab of ["packages", "accounts", "grants", "usage"])
    $(tab).onclick = () => {
      mode = tab;
      $("librarySearch").hidden = $("libraryEmpty").hidden = true;
      $("librarySearch").value = "";
      const users = mode === "accounts";
      $("createPerson").hidden = !users;
      $("manageTitle").textContent = users
        ? "Users & keys"
        : "Install services";
      $("manageHint").textContent = users
        ? "Create an account, set its password and assign services in Settings. Clients can run models. Viewers monitor only. Operators also control services. Admins manage configuration and grants."
        : "Approved packages only. Files are verified before registration. Existing files are never replaced.";
      if (mode === "usage") {
        $("manageTitle").textContent = "Service usage";
        $("manageHint").textContent =
          "Admitted requests by account and service, including today (UTC). Upstream failures count. Bars compare 30-day totals to the busiest account and service pair.";
      }
      if (mode === "grants") {
        $("manageTitle").textContent = "Service access";
        $("manageHint").textContent =
          "New users start with no services. Admins have access to every service. Changes apply to existing keys.";
      }
      dialog.showModal();
      loadManagement();
    };
}

{
  const authFailure =
    "Check your sign-in details and use a fresh authenticator code if configured.";
  const me = (body) => request("me", "POST", body);
  async function signin(body) {
    const res = await fetch("/auth/login", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
    });
    if (!res.ok)
      throw Error(
        res.status === 429
          ? "Too many requests. Retry in one minute."
          : authFailure,
      );
    return res.json();
  }
  async function passkey(register, body) {
    if (location.hostname !== "localhost")
      throw Error(
        "Open this dashboard at http://localhost:" +
          location.port +
          " to use passkeys.",
      );
    const api = register ? me : signin;
    const kind = register ? "register" : "passkey";
    const { options, nonce } = await api({ ...body, action: kind + "-start" });
    if (!window.PublicKeyCredential?.parseCreationOptionsFromJSON)
      throw Error("Use a browser with WebAuthn JSON support.");
    if (register) {
      options.authenticatorSelection = {
        ...options.authenticatorSelection,
        residentKey: "required",
        requireResidentKey: true,
        userVerification: "required",
      };
    }
    const publicKey = register
      ? PublicKeyCredential.parseCreationOptionsFromJSON(options)
      : PublicKeyCredential.parseRequestOptionsFromJSON(options);
    const cred = await navigator.credentials[register ? "create" : "get"]({
      publicKey,
    });
    return api({
      action: kind + "-finish",
      nonce,
      name: body.name,
      code: body.code,
      credential: { id: cred.id, ...cred.toJSON().response },
    });
  }
  async function connect(withPasskey) {
    const body = {
      action: "login",
      name: $("loginName").value.trim(),
      code: $("loginCode").value,
    };
    if (!body.name) {
      $("loginName").reportValidity();
      return;
    }
    $("accessError").textContent = "";
    try {
      const result = withPasskey
        ? await passkey(false, body)
        : await signin({ ...body, password: $("loginPassword").value });
      token = result.session;
      await refresh();
    } catch (e) {
      $("accessError").textContent = e.message;
    } finally {
      $("loginPassword").value = $("loginCode").value = "";
    }
  }
  $("signIn").onsubmit = (e) => {
    e.preventDefault();
    connect(false);
  };
  $("usePasskey").onclick = () => connect(true);
  const dialog = $("security");
  let nonce = "";
  function wipe() {
    nonce = "";
    for (const id of [
      "personalSecret",
      "currentPassword",
      "currentCode",
      "nextPassword",
    ])
      $(id).value = "";
    $("revealPersonal").hidden = $("otpSetup").hidden = true;
    $("otpSeed").textContent = "";
    $("otpImage").removeAttribute("src");
    $("personalKeys").replaceChildren();
  }
  $("exitSecurity").onclick = () => {
    wipe();
    dialog.close();
  };
  dialog.onclose = wipe;
  $("personalSecret").onclick = (e) => e.target.select();
  let pending = false;
  async function security(action, id) {
    if (pending) return;
    pending = true;
    $("securityMessage").textContent = "";
    try {
      const body = { action, id };
      if (!["info", "issue", "revoke"].includes(action))
        Object.assign(body, {
          password: $("currentPassword").value,
          code: $("currentCode").value,
          nonce,
        });
      if (action === "password") body.new_password = $("nextPassword").value;
      const result =
        action === "register" ? await passkey(true, body) : await me(body);
      if (result.signed_out) {
        location.reload();
        return;
      }
      if (!dialog.open) return;
      if (action === "totp-start") {
        nonce = result.nonce;
        const img = new Blob([result.options.svg], { type: "image/svg+xml" });
        const url = URL.createObjectURL(img);
        $("otpImage").onload = () => URL.revokeObjectURL(url);
        $("otpImage").src = url;
        $("otpSeed").textContent = result.options.seed;
        $("otpSetup").hidden = false;
        $("currentCode").focus();
        return;
      }
      $("personalSecret").value = result.secret || "";
      $("revealPersonal").hidden = !result.secret;
      const info = action === "info" ? result : await me({ action: "info" });
      $("personalKeys").replaceChildren(
        ...info.keys.map((k) => {
          const line = node("div", "", "actions");
          line.append(
            node(
              "small",
              k.id.slice(0, 10) +
                " · " +
                new Date(k.issued * 1000).toLocaleString(),
            ),
            button("Revoke", () => {
              if (confirm("Revoke this key?")) security("revoke", k.id);
            }),
          );
          return line;
        }),
      );
      $("registerPasskey").textContent = info.passkey
        ? "Remove passkey"
        : "Add passkey";
      $("registerPasskey").onclick = () =>
        security(info.passkey ? "remove-passkey" : "register");
      $("toggleOtp").textContent = info.totp ? "Disable 2FA" : "Set up 2FA";
      $("toggleOtp").onclick = () =>
        security(info.totp ? "remove-totp" : "totp-start");
    } catch (e) {
      $("securityMessage").textContent =
        e.message === errors[401] ? authFailure : e.message;
      if (action === "totp-confirm") {
        $("otpSetup").hidden = true;
        $("securityMessage").textContent += " Restart setup to try again.";
      }
    } finally {
      pending = false;
    }
  }
  $("personal").onclick = () => {
    wipe();
    dialog.showModal();
    $("issuePersonal").hidden = snapshot.role === "viewer";
    security("info");
  };
  $("issuePersonal").onclick = () => security("issue");
  $("confirmOtp").onclick = () => security("totp-confirm");
  $("changePassword").onclick = () => security("password");
}

// The server decides whether an unclaimed installation exists.
{
  let upgrading = false;
  const show = (required) => {
    $("setup").hidden = !required;
    $("login").hidden = required || !!snapshot;
    $("setupBack").hidden = !upgrading;
  };
  fetch("/auth/setup", {
    cache: "no-store",
    redirect: "error",
    headers: invitation ? { Authorization: invitation } : {},
  })
    .then((r) => r.json())
    .then((data) => {
      if (!data.required) invitation = "";
      show(data.required);
    })
    .catch(() => show(false));
  $("upgrade").onclick = () => {
    invitation = "";
    upgrading = true;
    generation++;
    clearTimeout(timer);
    $("console").hidden = $("navigation").hidden = true;
    show(true);
    $("setupName").focus();
  };
  $("setupBack").onclick = () => {
    $("setupForm").reset();
    upgrading = false;
    show(false);
    refresh();
  };
  $("setupForm").onsubmit = async (e) => {
    e.preventDefault();
    const password = $("setupPassword").value;
    const name = $("setupName").value.trim();
    const error = $("setupError");
    if (password !== $("setupRepeat").value) {
      error.textContent = "Passwords do not match.";
      return;
    }
    if (new TextEncoder().encode(password).length > 256) {
      error.textContent = "Choose a shorter password.";
      return;
    }
    $("setupSubmit").disabled = true;
    error.textContent = "";
    try {
      const res = await fetch(upgrading ? "/admin/setup" : "/auth/setup", {
        method: "POST",
        redirect: "error",
        headers: {
          "Content-Type": "application/json",
          ...(invitation ? { Authorization: invitation } : {}),
          ...(upgrading ? { Authorization: "Bearer " + token } : {}),
        },
        body: JSON.stringify({ name, password }),
      });
      if (!res.ok) {
        if (invitation && res.status === 403) {
          error.textContent =
            "Setup access expired. Reopen the dashboard from your launcher.";
          return;
        }
        error.textContent =
          res.status === 409
            ? "This username is taken or setup has finished. Refresh to sign in."
            : res.status === 403
              ? "Use the configured localhost address to complete setup."
              : "Could not create the account. Check your details and retry.";
        return;
      }
      invitation = "";
      token = (await res.json()).session;
      $("setupForm").reset();
      upgrading = false;
      snapshot = null;
      show(false);
      $("login").hidden = true;
      location.hash = "overview";
      await refresh();
      if (!snapshot) $("login").hidden = false;
    } catch {
      error.textContent = "Connection lost. Refresh before trying again.";
    } finally {
      $("setupSubmit").disabled = false;
    }
  };
}

function renderIdle(s, canEdit) {
  const workers = s.catalog.services.filter(
    (x) => x.idle,
  );
  $("idlePanel").hidden = !canEdit;
  if (!canEdit) return;
  $("commandsButton").hidden = !s.idle_commands_enabled;
  $("commandHint").hidden = s.idle_commands_enabled || s.role !== "owner" || !s.session;
  const list = $("idleRows");
  const live = new Set(workers.map((x) => x.id));
  for (const row of [...list.children])
    if (!live.has(row.dataset.worker)) row.remove();
  for (const spec of workers) {
    const state = s.services.find((x) => x.id === spec.id);
    if (!state) continue;
    let row = list.querySelector('[data-worker="' + spec.id + '"]');
    if (!row) {
      row = node("div", "", "preference");
      row.dataset.worker = spec.id;
      const info = node("div");
      info.append(node("strong"), node("p"));
      const actions = node("div", "", "actions");
      const current = () => snapshot.catalog.services.find((x) => x.id === spec.id);
      actions.append(
        button("Configure", () => openForm(current())),
        button("Enable", async (e) => {
          const btn = e.currentTarget;
          const worker = current();
          if (!worker) return;
          if (!worker.enabled && !confirm("Allow this workload to start automatically when its GPUs are idle?")) return;
          btn.disabled = true;
          try {
            await request("services/" + worker.id + (worker.enabled ? "/stop" : "/auto"), "POST");
            await refresh();
          } catch (err) {
            message(err.message);
          } finally {
            btn.disabled = false;
          }
        }),
      );
      row.append(info, actions);
      list.append(row);
    }
    const [info, actions] = row.children;
    const ids = state.devices.length ? state.devices : spec.resources.gpu_ids;
    const eligible = ids.length ? ids : Object.keys(s.catalog.budget.gpus);
    const readings = s.host?.gpus?.flatMap((g, i) =>
      eligible.includes(g.id) ? ["GPU " + i + " · " + (g.temperature ?? "—") + " °C" +
        (s.idle_cooldowns?.[g.id] ? " · " + fmtDuration(s.idle_cooldowns[g.id] * 1000) + " rest left" : "")] : []
    ) || [];
    const status = state.idle_wait_ms != null
      ? "Starts in " + Math.ceil(state.idle_wait_ms / 1000) + " s"
      : reason(state.error || (state.state === "cold" && state.blocked_by) || state.state);
    info.firstChild.textContent = spec.name;
    info.lastChild.textContent = [
      spec.enabled ? status : state.state === "cold" ? "Paused" : status,
      spec.idle.delay_ms / 1000 + " s idle delay",
      ...readings,
      ...(spec.idle.thermal ? [spec.idle.thermal.cutoff_c + " °C cutoff", spec.idle.thermal.cooldown_s + " s cooldown"] : []),
    ].join(" · ");
    actions.firstChild.disabled = spec.enabled || !["cold", "error"].includes(state.state);
    actions.lastChild.textContent = spec.enabled ? "Pause" : "Enable";
  }
}

$("addIdle").onclick = () => $("newWorker").onclick();
{
  const modal = $("commandDialog");
  const picker = $("commandPick");
  let data;
  function pick() {
    const id = picker.value;
    const profile = id ? data.commands[id] : null;
    const worker = snapshot.catalog.services.find((s) => s.id === id);
    $("commandId").value = id;
    $("commandId").readOnly = !!id;
    $("commandPath").value = profile?.executable ?? "";
    $("commandDir").value = profile?.work_dir ?? "";
    $("commandArgs").value = profile?.args.join("\n") ?? "";
    $("commandDelete").hidden = !id || !!worker;
    $("commandSave").disabled = !!worker?.enabled;
    $("commandSave").textContent = worker ? "Save command" : "Save and configure worker";
    $("commandStatus").textContent = worker?.enabled
      ? "Pause this worker before changing its command."
      : "Arguments are passed directly. No shell expansion or quoting is needed.";
  }
  $("commandsButton").onclick = async () => {
    try {
      data = await request("idle-commands");
      picker.replaceChildren(new Option("New command", ""),
        ...Object.keys(data.commands).map((id) => new Option(id, id)));
      pick();
      modal.showModal();
    } catch (err) {
      message(err.message);
    }
  };
  picker.onchange = pick;
  $("commandClose").onclick = () => modal.close();
  modal.onclose = () => {
    data = null;
    $("commandForm").reset();
    picker.replaceChildren();
  };
  async function write(remove) {
    const id = $("commandId").value;
    if (!picker.value && Object.hasOwn(data.commands, id)) {
      $("commandStatus").textContent = "Select the existing command to edit it.";
      return;
    }
    if (!confirm(remove ? "Delete this command profile?" :
      "Trust this command to run with the gateway account’s permissions?")) return;
    const payload = {id, remove, revision: data.revision};
    if (!remove) payload.profile = {
      executable: $("commandPath").value.trim(),
      args: $("commandArgs").value ? $("commandArgs").value.split("\n") : [],
      port: 0,
      work_dir: $("commandDir").value.trim() || null,
    };
    $("commandSave").disabled = $("commandDelete").disabled = true;
    try {
      await request("idle-commands", "PUT", payload);
      modal.close();
      await refresh();
      if (!remove && !snapshot.catalog.services.some((s) => s.id === id)) {
        $("newWorker").onclick();
        $("profile").value = id;
        field("backend").value = "process";
        $("profile").onchange();
      }
    } catch (err) {
      $("commandStatus").textContent = err.message;
    } finally {
      $("commandSave").disabled = $("commandDelete").disabled = false;
    }
  }
  $("commandDelete").onclick = () => write(true);
  $("commandForm").onsubmit = (event) => {
    event.preventDefault();
    write(false);
  };
}
