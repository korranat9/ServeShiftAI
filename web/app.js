"use strict";
const $ = (id) => document.getElementById(id);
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
  409: "This service is busy or the registry changed. Wait for idle, drain if ready, then reopen the editor.",
  422: "Check IDs, unique aliases, limits and the local profile for this port.",
  400: "Some fields are missing or invalid.",
};
async function request(path, method = "GET", payload) {
  const res = await fetch("/admin/" + path, {
    method,
    headers: {
      Authorization: "Bearer " + token,
      "Content-Type": "application/json",
    },
    body: JSON.stringify(payload),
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
  for (const section of ["overview", "services", "queue"])
    $(section).hidden = page !== "overview" && page !== section;
  $("title").textContent = page[0].toUpperCase() + page.slice(1);
  document.querySelectorAll("nav a").forEach((a) => {
    if (a.hash === "#" + page) a.setAttribute("aria-current", "page");
    else a.removeAttribute("aria-current");
  });
}
window.addEventListener("hashchange", navigate);

let previous;
function render(s) {
  const specs = s.catalog.services;
  const enabled = specs.filter((x) => x.enabled);
  $("connection").textContent = "Gateway online";
  $("updated").textContent = "Updated " + new Date().toLocaleTimeString();
  if (previous === JSON.stringify(s)) return;
  previous = JSON.stringify(s);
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
  $("waiting").textContent = s.queue.length;
  $("longest").textContent = s.queue.length
    ? "Longest wait " + Math.max(...s.queue.map((x) => x.wait_ms)) + " ms"
    : "Queue clear";
  $("revision").textContent = "Revision " + s.catalog.revision;
  const rows = specs.map((spec) => {
    const state = s.services.find((x) => x.id === spec.id);
    const row = node("div", "", "item");
    const label = node("div", "");
    label.append(
      node(
        "span",
        spec.enabled ? state.state : "disabled",
        "tag " + state.state,
      ),
      node("small", state.error || spec.backend),
    );
    const actions = node("div", "", "actions");
    actions.append(
      button(
        "Drain",
        async () => {
          try {
            message();
            await request("services/" + spec.id + "/drain", "POST");
            await refresh();
          } catch (e) {
            message(e.message);
          }
        },
        state.active !== 0 || state.state !== "ready",
      ),
      button("Edit", () => openForm(spec)),
    );
    row.append(
      pair(spec.name, spec.aliases.join(", ")),
      label,
      pair(state.active + " / " + spec.concurrency, "In flight"),
      pair(
        spec.slots + " slot" + (spec.slots === 1 ? "" : "s"),
        "Priority " + spec.priority,
      ),
      actions,
    );
    return row;
  });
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
  const queue = s.queue.map((t, i) => {
    const row = node("div", "", "item");
    row.append(
      pair(t.service, "Position " + (i + 1)),
      pair(t.wait_ms + " ms", "Wait time"),
      pair(t.reason, "Waiting for"),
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
  port.disabled = kind === "mock";
  port.min = port.disabled ? 0 : 1024;
  if (port.disabled) port.value = 0;
  else if (Number(port.value) === 0) port.value = 8080;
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
    if (name === "enabled") field(name).checked = value;
    else field(name).value = Array.isArray(value) ? value.join(", ") : value;
  }
  field("slots").max = snapshot.capacity;
  field("id").readOnly = !!editing;
  $("editTitle").textContent = editing ? "Edit service" : "Add service";
  $("remove").hidden = !editing;
  $("editError").textContent = "";
  controller();
  editor.showModal();
}
field("backend").onchange = controller;
$("add").onclick = () => openForm();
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
  const services = editing
    ? draft.services.map((x) => (x.id === editing ? spec : x))
    : [...draft.services, spec];
  commit({ ...draft, services });
};
navigate();
