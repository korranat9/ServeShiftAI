"use strict";
const updateOperations = (() => {
  const dialog = $("operations"),
    msg = $("opsMessage");
  let view = "",
    serial = 0,
    lastPoll = 0,
    limits = [],
    historyData,
    latest = 0,
    notified,
    username,
    admin = false;
  const stamp = (t) =>
    new Date(t * 1000).toLocaleString([], {
      month: "short",
      day: "numeric",
      hour: "2-digit",
      minute: "2-digit",
    });
  const pref = () => "serveshiftai.notifications." + username;
  const opted = () => {
    try {
      return (
        "Notification" in window &&
        Notification.permission === "granted" &&
        localStorage.getItem(pref()) === "yes"
      );
    } catch {
      return false;
    }
  };
  function inbox(data) {
    const events = data.events;
    const unread = events.filter((e) => !e.seen);
    const newest = events[0]?.id || 0;
    $("alertBadge").hidden = !unread.length;
    $("alertBadge").textContent =
      unread.length + " unread · " + (unread[0]?.message || "");
    if (notified != null && unread[0]?.id > notified && opted()) {
      try {
        new Notification("ServeShiftAI", {
          body: unread[0].message,
          tag: "ssa-" + newest,
        });
      } catch {
        /* The shared inbox stays available. */
      }
    }
    notified = newest;
    if (view !== "alertView") return;
    latest = newest;
    $("ackAlerts").disabled = !unread.length;
    const list = $("alertList");
    list.replaceChildren();
    if (!events.length) list.append(node("p", "No alerts recorded."));
    for (const e of events) {
      const item = node("article", "");
      item.append(
        node(e.seen ? "span" : "strong", e.message),
        node("small", stamp(e.ts) + (e.seen ? "" : " · Unread")),
      );
      list.append(item);
    }
  }
  function plot() {
    if (!historyData) return;
    const { points, now, step } = historyData;
    const span = Number($("gpuPeriod").value) * 3600;
    const key = Number($("gpuMetric").value),
      unit = key === 5 ? " °C" : key === 6 ? " W" : "%";
    const box = $("gpuPlot");
    box.replaceChildren();
    box.append(
      node(
        "p",
        (key === 5 ? "Peak" : "Average") +
          " per " +
          (step < 60 ? step + " seconds" : step / 60 + " minutes") +
          " · Local time · Gaps indicate missing samples.",
      ),
    );
    if (!points.length)
      box.append(
        node(
          "p",
          "No GPU samples in this period. Live hosts record every 30 seconds.",
        ),
      );
    const top = Math.max(100, ...points.map((p) => p[key] || 0));
    for (const id of new Set(points.map((p) => p[1]))) {
      const samples = points.filter((p) => p[1] === id),
        values = samples.filter((p) => p[key] != null);
      const panel = node("section", "");
      panel.append(node("strong", samples[0][2] + " · " + id.slice(-6)));
      box.append(panel);
      if (!values.length) {
        panel.append(node("p", "Sensor unavailable."));
        continue;
      }
      const label = (p) => stamp(p[0]) + " · " + p[key] + unit;
      const detail = node(
        "p",
        label(values.at(-1)) +
          " · Peak " +
          Math.max(...values.map((p) => p[key])) +
          unit,
      );
      const chart = svgEl("svg", {
        viewBox: "0 0 640 150",
        role: "img",
        "aria-label": detail.textContent,
      });
      for (const n of [0, 0.5, 1]) {
        const y = 132 - 116 * n;
        chart.append(
          svgEl("line", {
            x1: 62,
            x2: 630,
            y1: y,
            y2: y,
            stroke: "var(--line)",
          }),
        );
        const tick = svgEl("text", {
          x: 1,
          y: y + 5,
          fill: "var(--muted)",
          "font-size": 14,
        });
        tick.textContent = Math.round(n * top) + unit;
        chart.append(tick);
      }
      const x = (p) => Math.max(62, 630 - (568 * (now - p[0])) / span);
      let path = "",
        prior;
      for (const p of values) {
        const y = 132 - (116 * p[key]) / top;
        path += (prior && p[0] - prior <= step ? "L" : "M") + x(p) + " " + y;
        chart.append(
          svgEl("circle", { cx: x(p), cy: y, r: 2, fill: "var(--green)" }),
        );
        prior = p[0];
      }
      chart.append(
        svgEl("path", {
          d: path,
          stroke: "var(--green)",
          "stroke-width": 2,
          fill: "none",
        }),
      );
      const axis = node("footer", "");
      axis.append(node("span", stamp(now - span)), node("span", stamp(now)));
      const initial = detail.textContent;
      chart.onpointermove = (e) => {
        const rect = chart.getBoundingClientRect(),
          pos = ((e.clientX - rect.left) * 640) / rect.width;
        const p = values.reduce((a, b) =>
          Math.abs(x(a) - pos) < Math.abs(x(b) - pos) ? a : b,
        );
        detail.textContent = label(p);
      };
      chart.onpointerleave = () => (detail.textContent = initial);
      panel.append(detail, chart, axis);
    }
  }
  function populate() {
    const a = limits.find((x) => x.name === $("limitUser").value);
    if (!a) return;
    $("dailyQuota").value = a.daily;
    $("rpm").value = a.rpm;
    $("limitCount").textContent =
      a.used + " today · " + a.recent + " in the last 60 seconds";
  }
  async function task(fn) {
    const n = ++serial;
    msg.textContent = "";
    const target = $(view);
    target.inert = true;
    try {
      const apply = await fn();
      if (serial === n) apply();
    } catch (e) {
      if (serial === n) msg.textContent = e.message;
    } finally {
      if (n === serial) target.inert = false;
    }
  }
  function loadPlot() {
    const period = $("gpuPeriod").value;
    return task(async () => {
      const data = await request("gpu-history?hours=" + period);
      return () => {
        historyData = data;
        plot();
      };
    });
  }
  function open(id, title) {
    view = id;
    msg.textContent = "";
    for (const el of ["limitsForm", "alertView", "chartView"])
      $(el).hidden = el !== id;
    $("opsTitle").textContent = title;
    dialog.showModal();
  }
  $("opsClose").onclick = () => dialog.close();
  dialog.onclose = () => {
    serial++;
    view = "";
    historyData = null;
    limits = [];
  };
  $("gpuHistory").onclick = () => {
    open("chartView", "GPU history");
    $("gpuPlot").replaceChildren();
    loadPlot();
  };
  $("gpuPeriod").onchange = loadPlot;
  $("gpuMetric").onchange = plot;
  $("limitUser").onchange = () => {
    msg.textContent = "";
    populate();
  };
  $("editLimits").onclick = () => {
    open("limitsForm", "Request limits");
    $("limitUser").replaceChildren();
    task(async () => {
      const data = await request("limits");
      return () => {
        limits = data;
        for (const x of limits) $("limitUser").add(new Option(x.name, x.name));
        populate();
      };
    });
  };
  $("limitsForm").onsubmit = (e) => {
    e.preventDefault();
    const body = {
      name: $("limitUser").value,
      daily: Number($("dailyQuota").value),
      rpm: Number($("rpm").value),
    };
    task(async () => {
      await request("limits", "POST", body);
      const data = await request("limits");
      return () => {
        limits = data;
        populate();
        msg.textContent = "Limits saved.";
      };
    });
  };
  function notifyLabel() {
    $("notifyToggle").textContent = opted()
      ? "Disable browser notifications"
      : "Enable browser notifications";
  }
  $("notifyToggle").onclick = async () => {
    try {
      const on = opted();
      if (!on && (await Notification.requestPermission()) !== "granted")
        throw Error();
      localStorage.setItem(pref(), on ? "no" : "yes");
      notifyLabel();
      msg.textContent = on
        ? "Browser notifications disabled."
        : "Notifications enabled while this dashboard is open.";
    } catch {
      msg.textContent =
        "Browser notifications unavailable. Check site permissions.";
    }
  };
  $("editAlerts").onclick = $("alertBadge").onclick = () => {
    open("alertView", "Alerts");
    notifyLabel();
    task(async () => {
      const data = await request("alerts");
      return () => {
        $("alertTemp").value = data.rules.temperature;
        $("alertVram").value = data.rules.vram;
        $("alertLimits").checked = data.rules.denials;
        $("alertErrors").checked = data.rules.errors;
        inbox(data);
      };
    });
  };
  $("rulesForm").onsubmit = (e) => {
    e.preventDefault();
    const rules = {
      temperature: Number($("alertTemp").value),
      vram: Number($("alertVram").value),
      errors: $("alertErrors").checked,
      denials: $("alertLimits").checked,
    };
    task(async () => {
      await request("alerts", "POST", rules);
      return () => {
        msg.textContent = "Alert rules saved.";
      };
    });
  };
  $("ackAlerts").onclick = () =>
    task(async () => {
      await request("alerts/ack", "POST", { through: latest });
      const data = await request("alerts");
      return () => inbox(data);
    });
  return (state, canEdit) => {
    username = state.username;
    admin = canEdit;
    $("limitPref").hidden = state.role !== "owner";
    $("alertPref").hidden = $("gpuHistory").hidden = !admin;
    if (!admin) {
      $("alertBadge").hidden = true;
      if (dialog.open) dialog.close();
      return;
    }
    if (Date.now() - lastPoll < 30000) return;
    lastPoll = Date.now();
    const seq = serial;
    request("alerts")
      .then((data) => {
        if (admin && seq === serial) inbox(data);
      })
      .catch(() => {});
    if (view === "chartView" && !$("chartView").inert) loadPlot();
  };
})();
