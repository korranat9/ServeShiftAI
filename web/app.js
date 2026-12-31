"use strict";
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
const errors = {
  401: "The admin token was rejected.",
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
    signal: AbortSignal.timeout(6000),
  });
  if (!res.ok)
    throw Error(errors[res.status] || "Gateway unavailable. Try again.");
  return res.status === 202 ? null : res.json();
}
function navigate() {
  const page = ["services", "queue"].includes(location.hash.slice(1))
    ? location.hash.slice(1)
    : "overview";
  for (const section of ["overview", "services", "queue", "activity"])
    $(section).hidden = page !== "overview" && page !== section;
  $("title").textContent = page[0].toUpperCase() + page.slice(1);
  document.querySelectorAll("nav a").forEach((a) => {
    if (a.hash === "#" + page) a.setAttribute("aria-current", "page");
    else a.removeAttribute("aria-current");
  });
}
window.addEventListener("hashchange", navigate);

let previous;
const friendly = {
  slots: "All service slots are in use",
  cpu: "Waiting for CPU capacity",
  ram: "Waiting for available RAM",
  vram_or_affinity: "Waiting for eligible GPUs and free VRAM",
  telemetry: "Waiting for hardware readings",
  paused: "Paused",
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
  while ($("history").children.length > 8) $("history").lastChild.remove();
  $("activity").hidden =
    location.hash === "#services" ||
    location.hash === "#queue" ||
    !$("history").children.length;
}
function deviceLabel(id) {
  const i = snapshot.host?.gpus?.findIndex((g) => g.id === id);
  return i >= 0 ? "GPU " + i : shortId(id);
}

function render(s) {
  const specs = s.catalog.services;
  const enabled = specs.filter((x) => x.enabled);
  $("connection").textContent = "Gateway online";
  $("updated").textContent = "Updated " + new Date().toLocaleTimeString();
  monitor(s);
  logActivity(s);
  const key = JSON.stringify([s.catalog, s.services, s.capacity]);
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
    const idleRows = [];
    const rows = specs
      .map((spec) => {
        const state = s.services.find((x) => x.id === spec.id);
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
            actions.append(button("Video", () => exploreService(spec, true)));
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
        actions.append(button("Edit", () => openForm(spec)));
        const r = spec.resources;
        const summary = [
          r.cpu_threads && r.cpu_threads + " CPU",
          r.ram_mib && r.ram_mib + " MiB RAM",
          r.gpu_count && r.gpu_count + " × " + r.vram_mib + " MiB VRAM",
        ]
          .filter(Boolean)
          .join(" · ");
        const info = pair(
          spec.name,
          spec.idle
            ? (spec.idle.preemptible ? "Interruptible" : "Protected") +
                " · " +
                (spec.idle.whole_host
                  ? "Whole host"
                  : r.gpu_ids.map(deviceLabel).join(", ") || "Any eligible GPU")
            : spec.operations.length
              ? "/services/" +
                spec.id +
                "/ · " +
                spec.operations.length +
                " routes"
              : spec.protocol === "comfy"
                ? "ComfyUI · approved workflow"
                : spec.aliases.join(", "),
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
        if (summary) info.append(node("small", summary));
        if (spec.enabled && state.blocked_by)
          info.append(node("small", reason(state.blocked_by)));
        if (state.devices.length)
          info.append(
            node(
              "small",
              "Assigned " + state.devices.map(deviceLabel).join(", "),
            ),
          );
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
              "Add a service to make its models discoverable.",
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
async function refresh() {
  clearTimeout(timer);
  const id = ++generation;
  try {
    const data = await request("status");
    if (id !== generation) return;
    snapshot = data;
    $("login").hidden = true;
    $("console").hidden = $("navigation").hidden = $("lock").hidden = false;
    render(snapshot);
  } catch (e) {
    if (id !== generation) return;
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
};
$("lock").onclick = () => {
  token = "";
  generation++;
  clearTimeout(timer);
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
  }
  const idle = $("interface").value === "idle";
  port.disabled = kind === "mock" || idle;
  port.parentElement.hidden = idle;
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
  else if (kind === "http" && Number(port.value) === 0) port.value = 8080;
  $("hint").textContent = {
    mock: "Synthetic replies for testing. No engine or GPU required.",
    http: "An existing HTTP server on 127.0.0.1. Draining releases the reservation only.",
    process:
      "The service ID and port must match a launch profile provided at startup.",
  }[kind];
}
function openForm(service) {
  message();
  draft = structuredClone(snapshot.catalog);
  editing = service?.id;
  form.reset();
  $("manual").open = false;
  $("idleDelay").value = service?.idle ? service.idle.delay_ms / 1000 : 60;
  $("restartDelay").value = (service?.idle?.restart_ms || 0) / 1000;
  $("wholeHost").checked = !!service?.idle?.whole_host;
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
        deviceName(id) + " · " + mb + " MiB",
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
  editor.showModal();
  editor.querySelector(".formbody").scrollTop = 0;
}
$("add").onclick = () => openForm();
$("newWorker").onclick = () => {
  openForm();
  $("interface").value = "idle";
  interfaceChanged(true);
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
      spec.aliases = el.value.split(",").map((x) => x.trim());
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
    return;
  }
  function gauge(title, value, percent, detail) {
    const card = node("div", "", "gauge");
    const line = node("div", "", "capline");
    line.append(node("strong", title), node("b", value));
    const bar = node("progress", "");
    bar.max = 100;
    bar.value = percent;
    bar.setAttribute("aria-label", title);
    card.append(line, bar, node("small", detail));
    return card;
  }
  const ram = h.ram_total_mib - h.ram_available_mib;
  const cards = [
    gauge(
      "CPU",
      Math.round(h.cpu_percent) + "%",
      h.cpu_percent,
      h.threads + " logical threads",
    ),
    gauge(
      "RAM",
      gib(ram),
      (100 * ram) / h.ram_total_mib,
      gib(h.ram_available_mib) + " available of " + gib(h.ram_total_mib),
    ),
  ];
  const metric = (x, unit) => (x == null ? "—" : Math.round(x) + unit);
  for (const [i, g] of (h.gpus || []).entries()) {
    const card = gauge(
      "GPU " + i,
      metric(g.utilization, "%"),
      g.utilization ?? 0,
      g.name + " · " + shortId(g.id),
    );
    card.title = g.id;
    card.append(
      node("small", gib(g.free_mib) + " free of " + gib(g.total_mib)),
      node(
        "small",
        [
          metric(g.temperature, " °C"),
          metric(g.watts, " W"),
          "Fan " + metric(g.fan, "%"),
        ].join(" · "),
      ),
    );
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
      node("div", status, "assignment" + (owners.length ? " assigned" : "")),
    );
    cards.push(card);
  }
  if (!h.gpus?.length) cards.push(pair("NVIDIA GPU", "Telemetry unavailable"));
  meters.replaceChildren(...cards);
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
  $("affinity").hidden = $("vram").disabled = !enabled;
  if (enabled && !Number($("vram").value)) $("vram").value = 1024;
}
$("count").oninput = gpuFields;
$("interface").onchange = () => interfaceChanged(true);
field("id").oninput = apiFields;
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

// Keep the inference credential separate from the admin session.
let chatModel, chatRequest;
function openChat(model) {
  chatModel = model;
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
  const key = $("clientKey").value.trim();
  if (key === token) {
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
        Authorization: "Bearer " + key,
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
