// Lightweight inline SVG charts and gauges. No external libraries or network access.
"use strict";
const SVG_NS = "http://www.w3.org/2000/svg";
const HISTORY_LIMIT = 60;
const telemetryHistory = {
  cpu: [],
  ram: [],
  gpus: new Map(),
};
const PALETTE = [
  "var(--green)",
  "#2f8f7b",
  "#5a8dee",
  "#d9822b",
  "#8e63ce",
  "#c9566e",
];

function svgEl(tag, attrs = {}) {
  const el = document.createElementNS(SVG_NS, tag);
  for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, String(v));
  return el;
}

function pushSeries(list, value) {
  const clamped = Math.max(0, Math.min(100, Number(value) || 0));
  list.push(clamped);
  while (list.length > HISTORY_LIMIT) list.shift();
  return list;
}

function recordTelemetry(host) {
  if (
    !host ||
    (host.sampled_ms && telemetryHistory.lastSample === host.sampled_ms)
  )
    return;
  telemetryHistory.lastSample = host.sampled_ms;
  const ramPct = host.ram_total_mib
    ? (100 * (host.ram_total_mib - host.ram_available_mib)) / host.ram_total_mib
    : 0;
  pushSeries(telemetryHistory.cpu, host.cpu_percent);
  pushSeries(telemetryHistory.ram, ramPct);
  const activeIds = new Set();
  for (const g of host.gpus || []) {
    activeIds.add(g.id);
    if (!telemetryHistory.gpus.has(g.id)) {
      telemetryHistory.gpus.set(g.id, { util: [], vram: [] });
    }
    const entry = telemetryHistory.gpus.get(g.id);
    const vramPct = g.total_mib
      ? (100 * (g.total_mib - g.free_mib)) / g.total_mib
      : 0;
    pushSeries(entry.util, g.utilization ?? 0);
    pushSeries(entry.vram, vramPct);
  }
  for (const id of telemetryHistory.gpus.keys()) {
    if (!activeIds.has(id)) telemetryHistory.gpus.delete(id);
  }
}

function resetTelemetryHistory() {
  telemetryHistory.lastSample = null;
  telemetryHistory.cpu.length = 0;
  telemetryHistory.ram.length = 0;
  telemetryHistory.gpus.clear();
}

function toneForPercent(pct) {
  if (pct >= 88) return "high";
  if (pct >= 68) return "mid";
  return "ok";
}

function sparkline(values, secondary = null, label = "History") {
  const w = 220;
  const h = 44;
  const pad = 4;
  const svg = svgEl("svg", {
    viewBox: `0 0 ${w} ${h}`,
    class: "sparkline",
    role: "img",
    "aria-label": label,
    preserveAspectRatio: "none",
  });
  // Subtle horizontal reference grid at 50% and 100%.
  for (const y of [pad, h / 2, h - pad]) {
    svg.append(
      svgEl("line", {
        x1: 0,
        x2: w,
        y1: y,
        y2: y,
        class: "sparkGrid",
      }),
    );
  }
  const pts = values.length > 1 ? values : [values[0] ?? 0, values[0] ?? 0];
  const coords = (arr) =>
    arr.map((v, i) => {
      const x = (i / Math.max(1, arr.length - 1)) * w;
      const y = h - pad - (Math.max(0, Math.min(100, v)) / 100) * (h - pad * 2);
      return [x.toFixed(1), y.toFixed(1)];
    });
  if (secondary && secondary.length) {
    const sPts =
      secondary.length > 1 ? secondary : [secondary[0], secondary[0]];
    const sc = coords(sPts);
    svg.append(
      svgEl("polyline", {
        fill: "none",
        points: sc.map((p) => p.join(",")).join(" "),
        class: "sparkSecondary",
      }),
    );
  }
  const main = coords(pts);
  const lineStr = main.map((p) => p.join(",")).join(" ");
  const areaStr = `0,${h - pad} ${lineStr} ${w},${h - pad}`;
  svg.append(svgEl("polygon", { points: areaStr, class: "sparkArea" }));
  svg.append(
    svgEl("polyline", {
      fill: "none",
      points: lineStr,
      class: "sparkLine",
    }),
  );
  const last = main[main.length - 1];
  svg.append(
    svgEl("circle", { cx: last[0], cy: last[1], r: 2.8, class: "sparkDot" }),
  );
  return svg;
}

function ringGauge(percent, primaryText, secondaryText = "") {
  const pct = Math.max(0, Math.min(100, Number(percent) || 0));
  const r = 21;
  const c = 2 * Math.PI * r;
  const offset = c * (1 - pct / 100);
  const wrap = node("div", "", "ringWrap " + toneForPercent(pct));
  const svg = svgEl("svg", {
    viewBox: "0 0 54 54",
    width: 54,
    height: 54,
    class: "ringSvg",
    "aria-hidden": "true",
  });
  svg.append(svgEl("circle", { cx: 27, cy: 27, r, class: "ringTrack" }));
  svg.append(
    svgEl("circle", {
      cx: 27,
      cy: 27,
      r,
      class: "ringFill",
      "stroke-dasharray": c.toFixed(2),
      "stroke-dashoffset": offset.toFixed(2),
      transform: "rotate(-90 27 27)",
    }),
  );
  const text = svgEl("text", {
    x: 27,
    y: secondaryText ? 25 : 30,
    "text-anchor": "middle",
    class: "ringText",
  });
  text.textContent = primaryText;
  svg.append(text);
  if (secondaryText) {
    const sub = svgEl("text", {
      x: 27,
      y: 35,
      "text-anchor": "middle",
      class: "ringSub",
    });
    sub.textContent = secondaryText;
    svg.append(sub);
  }
  wrap.append(svg);
  return wrap;
}

function allocationMap(snapshot) {
  const host = snapshot.host;
  const gpus = host?.gpus || [];
  if (!gpus.length) return null;
  const box = node("div", "", "allocMap");
  const head = node("div", "", "allocHead");
  head.append(
    node("strong", "GPU memory allocation"),
    node(
      "small",
      "Bars show service reservations · Free memory is measured on the host",
    ),
  );
  box.append(head);
  const colorById = new Map();
  let colorIdx = 0;
  const colorFor = (id) => {
    if (!colorById.has(id)) {
      colorById.set(id, PALETTE[colorIdx++ % PALETTE.length]);
    }
    return colorById.get(id);
  };
  const legendItems = new Map();
  const gib = (mb) => (mb / 1024).toFixed(1) + " GiB";

  for (const [idx, g] of gpus.entries()) {
    const row = node("div", "", "allocRow");
    const total = Math.max(1, g.total_mib);
    const freeDevice = Math.max(0, Math.min(total, g.free_mib));
    const owners = snapshot.services.filter((s) => s.devices.includes(g.id));
    let reservedSum = 0;
    const segments = [];
    for (const st of owners) {
      const spec = snapshot.catalog.services.find((x) => x.id === st.id);
      if (!spec) continue;
      const mb = Math.min(total - reservedSum, spec.resources.vram_mib || 0);
      if (mb > 0) {
        const color = colorFor(spec.id);
        segments.push({ label: spec.name, mb, color });
        legendItems.set(spec.name, color);
        reservedSum += mb;
      }
    }
    const available = snapshot.free.gpus[g.id];
    const label = node("div", "", "allocLabel");
    label.append(
      node("strong", "GPU " + idx),
      node("small", gib(freeDevice) + " free / " + gib(total)),
    );
    const meters = node("div", "", "allocMeters");
    const bar = node("div", "", "allocBar");
    const reservation = gib(reservedSum) + " reserved";
    const scheduler =
      available === undefined
        ? "Outside budget"
        : gib(available) +
          (snapshot.free.live ? " schedulable" : " simulated capacity left");
    bar.title =
      segments.map((seg) => seg.label + " " + gib(seg.mb)).join(" · ") ||
      "No reservations";
    for (const seg of segments) {
      const piece = node("i", "");
      piece.style.width = ((seg.mb / total) * 100).toFixed(2) + "%";
      piece.style.background = seg.color;
      piece.title = seg.label + " · " + gib(seg.mb);
      bar.append(piece);
    }
    meters.append(bar, node("small", reservation + " · " + scheduler));
    row.append(label, meters);
    box.append(row);
  }
  const legend = node("div", "", "allocLegend");
  for (const [name, color] of legendItems.entries()) {
    const item = node("span", "", "legendItem");
    const dot = node("i", "");
    dot.style.background = color;
    item.append(dot, name);
    legend.append(item);
  }
  const freeItem = node("span", "", "legendItem");
  const freeDot = node("i", "", "legendFree");
  freeItem.append(freeDot, "Unreserved");
  legend.append(freeItem);
  box.append(legend);
  return box;
}
