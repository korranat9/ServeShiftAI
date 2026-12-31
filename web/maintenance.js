"use strict";
function filterSettings() {
  const query = $("settingFilter").value.trim().toLowerCase();
  let count = 0;
  for (const item of document.querySelectorAll(
    "#settings .preference, .systemGrid button",
  )) {
    const match = item.textContent.toLowerCase().includes(query);
    item.classList.toggle("filtered", !match);
    if (match && !item.closest("[hidden]:not(#settings)")) count++;
  }
  $("settingsCount").textContent = query ? count + " results" : "";
}
$("settingFilter").oninput = filterSettings;
{
  const modal = $("maintenance"),
    status = $("sysStatus"),
    tools = $("sysTools"),
    rows = $("sysRows");
  let busy = false;
  const send = (action, target = "") =>
    request("maintenance", "POST", { action, target });
  const localTime = (sec) => new Date(sec * 1000).toLocaleString();
  async function work(fn) {
    if (busy) return;
    busy = true;
    tools.inert = rows.inert = true;
    status.textContent = "Working…";
    try {
      await fn();
    } catch (e) {
      status.textContent =
        e.message === errors[409]
          ? "Gateway busy. Stop running services and wait for requests to finish."
          : "Operation failed. Check connectivity and the local installation. No success was confirmed.";
    } finally {
      tools.inert = rows.inert = busy = false;
    }
  }
  function activate(action, target) {
    const restore = action === "restore";
    const message = restore
      ? "Restore " +
        target +
        "? This replaces accounts, credentials, settings and history, and signs everyone out. Previously revoked keys may become valid again."
      : "Install v" +
        target +
        "? The gateway will create a backup and restart.";
    if (!confirm(message)) return;
    work(async () => {
      const data = await send(action, target);
      if (!data.scheduled) throw Error();
      status.textContent = "Restart scheduled. Reconnecting…";
      tools.replaceChildren();
      rows.replaceChildren();
      for (let i = 0; i < 60; i++) {
        await new Promise((resolve) => setTimeout(resolve, 2000));
        try {
          const res = await send("list");
          if (res.job?.result === "failed") {
            status.textContent =
              "Maintenance failed. Review the user service on the host.";
            return;
          }
          if (res.job?.result === "completed" && res.job.action === action) {
            location.reload();
            return;
          }
        } catch (e) {
          if (e.message === errors[401]) {
            location.reload();
            return;
          }
        }
      }
      status.textContent =
        "Still waiting. Reload and check the last operation before retrying.";
    });
  }
  function backups(data) {
    rows.replaceChildren();
    const job = data.job;
    status.textContent = job
      ? job.action + " · " + job.result + " · " + localTime(job.time)
      : "";
    if (!data.backups.length) rows.append(node("p", "No snapshots yet."));
    for (const b of data.backups) {
      const item = node("section", "");
      const iso = b.id.replace(
        /^(\d{4})(\d{2})(\d{2})T(\d{2})(\d{2})(\d{2}).*$/,
        "$1-$2-$3T$4:$5:$6Z",
      );
      item.append(
        pair(
          new Date(iso).toLocaleString(),
          (b.size / 1048576).toFixed(2) + " MiB",
        ),
        button("Restore", () => activate("restore", b.id)),
      );
      rows.append(item);
    }
  }
  function logs(events) {
    tools.replaceChildren();
    const input = node("input", "");
    input.type = "search";
    input.placeholder = "Filter by route, time or status";
    input.setAttribute("aria-label", "Search system logs");
    const show = () => {
      rows.replaceChildren();
      let count = 0;
      for (const event of events) {
        const when = localTime(event.time);
        if (
          !(when + " " + event.action + " " + event.status)
            .toLowerCase()
            .includes(input.value.toLowerCase().trim())
        )
          continue;
        const item = node("section", "");
        item.append(
          pair(event.action, when),
          node(
            "strong",
            String(event.status),
            event.status >= 400 ? "sysFail" : "sysOk",
          ),
        );
        rows.append(item);
        count++;
      }
      status.textContent = count + " events";
    };
    input.oninput = show;
    tools.append(
      input,
      button("Refresh", () =>
        work(async () => {
          const data = await send("logs");
          events = data.events;
          show();
        }),
      ),
    );
    show();
  }
  function open(view) {
    if (busy) return;
    tools.replaceChildren();
    rows.replaceChildren();
    $("sysHeading").textContent = view;
    $("sysInfo").textContent = "";
    modal.showModal();
    work(async () => {
      const data = await send("logs");
      if (view === "System logs") {
        $("sysInfo").textContent =
          "Latest 300 gateway actions and HTTP errors since restart. Request bodies, query strings and credentials are excluded.";
        logs(data.events);
        return;
      }
      $("sysInfo").textContent = "Installed version " + data.version;
      if (view === "Updates" && data.managed) {
        tools.append(
          button("Check for updates", () =>
            work(async () => {
              rows.replaceChildren();
              const check = await send("check");
              status.textContent = !check.latest
                ? "No published stable release found."
                : check.available
                  ? "Version " + check.latest + " available."
                  : "Up to date · Latest stable release " + check.latest;
              if (check.available && data.managed)
                rows.append(
                  button("Install v" + check.latest, () =>
                    activate("install", check.latest),
                  ),
                );
            }),
          ),
        );
        status.textContent = "Checks the official GitHub release on request.";
      }
      if (!data.managed) {
        status.textContent =
          "Backup, restore and automatic installation require the managed Linux installer.";
        if (view === "Updates") {
          const link = node("a", "View official releases");
          link.href = "https://github.com/korranat9/ServeShiftAI/releases";
          link.rel = "noreferrer";
          link.target = "_blank";
          tools.append(link);
        }
        return;
      }
      if (view === "Backups") {
        $("sysInfo").textContent =
          "Daily local snapshots include accounts, keys, settings and archived media. Model files and runtimes stay in place.";
        tools.append(
          button("Back up now", () =>
            work(async () => backups(await send("backup"))),
          ),
        );
        backups(await send("list"));
      }
    });
  }
  $("openLogs").onclick = () => open("System logs");
  $("openBackups").onclick = () => open("Backups");
  $("openUpdates").onclick = () => open("Updates");
  $("sysClose").onclick = () => modal.close();
}
