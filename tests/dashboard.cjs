const { chromium } = require("playwright-core"),
  assert = require("node:assert/strict");
(async () => {
  const b = await chromium.launch({ channel: "chrome", headless: true });
  try {
    const page = await b.newPage({ viewport: { width: 1280, height: 840 } });
    page.setDefaultTimeout(7000);
    page.on("pageerror", (e) => {
      console.error(e);
      process.exitCode = 1;
    });
    // Documentation screenshots use fixed synthetic telemetry only.
    if (process.env.DOC_SCREENSHOTS === "1") {
      let tick = 0;
      const cpuCurve = [12, 16, 22, 19, 25, 21, 18];
      const gpu0Curve = [4, 12, 24, 18, 14, 11, 8];
      const gpu1Curve = [2, 5, 9, 6, 4, 3, 2];
      await page.route("**/admin/status", async (route) => {
        const response = await route.fetch();
        const json = await response.json();
        const idx = Math.min(tick++, cpuCurve.length - 1);
        json.host = {
          sampled_ms: Date.now(),
          threads: 24,
          cpu_percent: cpuCurve[idx],
          ram_total_mib: 65536,
          ram_available_mib: 51200 - idx * 256,
          gpus: ["gpu-a", "gpu-b"].map((id, i) => ({
            id,
            name: "Example GPU",
            total_mib: 16384,
            free_mib: i === 0 ? 12288 : 13312,
            utilization: i === 0 ? gpu0Curve[idx] : gpu1Curve[idx],
            temperature: 44 - i * 4,
            fan: 32 - i * 4,
            watts: 26 - i * 6,
            compute_mib: 4096,
          })),
        };
        await route.fulfill({ response, json });
      });
    }
    await page.goto("http://127.0.0.1:" + process.env.TEST_PORT + "/");
    await page.emulateMedia({ colorScheme: "dark" });
    await page.waitForSelector("html[data-theme=dark]");
    await page.selectOption("#theme", "light");
    await page.reload();
    await page.waitForSelector("html[data-theme=light]");
    await page.click("#recovery summary");
    await page.fill("#secret", process.env.TEST_ADMIN);
    await page.click("#access button");
    const go = async (tab) => {
      await page.click('nav a[href="#' + tab + '"]');
      await page.waitForSelector("#" + tab);
    };
    await page.waitForSelector("#meters progress");
    assert(await page.isHidden("#services"));
    await page.setViewportSize({ width: 390, height: 820 });
    for (const tab of ["overview", "queue", "settings"]) {
      await go(tab);
      assert(
        await page.evaluate(
          () => document.documentElement.scrollWidth <= innerWidth,
        ),
      );
    }
    await page.setViewportSize({ width: 1280, height: 840 });

    await page.click("#editAlerts");
    await page.getByText("No alerts recorded.").waitFor();
    await page.fill("#alertTemp", "81");
    await page.check("#alertLimits");
    await page.click("#rulesForm .primary");
    await page.getByText("Alert rules saved.").waitFor();
    await page.click("#opsClose");
    await page.click("#editAlerts");
    await page.waitForSelector("#alertView:not([inert])");
    assert.equal(await page.inputValue("#alertTemp"), "81");
    await page.click("#opsClose");
    await go("overview");
    await page.route("**/admin/gpu-history?*", (route) =>
      route.fulfill({
        json: {
          now: 1800000000,
          step: 30,
          points: [
            [1799999970, "a", "Test GPU", 35, 40, 67, 100],
            [1800000000, "a", "Test GPU", 50, 42, 69, 123],
            [1800000000, "b", "Test GPU", 10, 50, null, 90],
          ],
        },
      }),
    );
    await page.click("#gpuHistory");
    await page.waitForSelector("#gpuPlot svg");
    assert.equal(await page.locator("#gpuPlot svg").count(), 2);
    await page.selectOption("#gpuPeriod", "168");
    await page.selectOption("#gpuMetric", "5");
    await page.getByText("Sensor unavailable.").waitFor();
    await page.click("#opsClose");
    await go("settings");
    await page.click("#usage");
    await page.getByText("No requests from named accounts yet.").waitFor();
    await page.click("#manageClose");
    await page.click("#accounts");
    await page.fill("#personName", "tester");
    await page.click("#createPerson button");
    await page
      .locator("#manageRows")
      .getByText("Issue API key", { exact: true })
      .click();
    await page.waitForSelector("#issuedSecret");
    assert((await page.inputValue("#issuedSecret")).startsWith("ssa_"));
    await page.click("#manageClose");
    assert(!(await page.inputValue("#issuedSecret")));
    await page.click("#editLimits");
    await page.selectOption("#limitUser", "tester");
    await page.fill("#dailyQuota", "100");
    await page.fill("#rpm", "12");
    await page.click("#limitsForm .primary");
    await page.getByText("Limits saved.").waitFor();
    assert.equal(await page.inputValue("#rpm"), "12");
    await page.click("#opsClose");
    await page.click("#grants");
    await page.locator(".grantGrid input").first().check();
    await page.getByRole("button", { name: "Save access" }).click();
    await page.getByText("Access updated.", { exact: true }).waitFor();
    await page.click("#manageClose");
    await page.click("#grants");
    await page.locator(".grantGrid input").first().waitFor();
    assert(await page.locator(".grantGrid input").first().isChecked());
    await page.click("#manageClose");
    await go("services");
    await page.route("**/admin/packages", (route) =>
      route.fulfill({
        json: ["tiny", "huge"].map((id, i) => ({
          service: {
            id,
            model: id,
            name: id,
            aliases: [],
            protocol: "chat",
            backend: "mock",
            slots: 1,
            resources: {
              cpu_threads: 0,
              ram_mib: 0,
              gpu_count: i * 100,
              vram_mib: 1,
            },
          },
          registered: false,
          bytes: 0,
        })),
      }),
    );
    await page.click("#packages");
    await page.getByText("Fits configured budget").waitFor();
    await page.fill("#librarySearch", "huge");
    assert(await page.getByText("Fits configured budget").isHidden());
    assert(await page.locator("#manageRows button:visible").isDisabled());
    await page.click("#manageClose");
    await page.unroute("**/admin/packages");
    await page.click("#packages");
    await page.getByText(/No packages configured/).waitFor();
    await page.click("#manageClose");
    await go("overview");
    await page.waitForSelector("#meters .sparkline");
    const allocation = await page.evaluate(
      () =>
        allocationMap({
          host: { gpus: [{ id: "gpu-a", total_mib: 16384, free_mib: 12288 }] },
          services: [{ id: "render", devices: ["gpu-a"] }],
          catalog: {
            services: [
              { id: "render", name: "Render", resources: { vram_mib: 8192 } },
            ],
          },
          free: { live: true, gpus: { "gpu-a": 0 } },
        }).textContent,
    );
    assert.match(allocation, /12.0 GiB free/);
    assert.match(allocation, /8.0 GiB reserved/);
    assert.match(allocation, /0.0 GiB schedulable/);
    await go("settings");
    await page.click("#resources");
    await page.click("#detect");
    assert(await page.isChecked("#live"));
    await page.click("#closeLimits");
    await page.click("#resources");
    await page.click("#budgetForm button.primary");
    await page.waitForSelector("#limits", { state: "hidden" });
    await go("services");
    await page.click("#add");
    // Verify auto-slug from Display name and quick-pick memory chips.
    await page.fill("[name=name]", "Object detection");
    assert.equal(await page.inputValue("[name=id]"), "object-detection");
    await page.fill("[name=id]", "vision");
    await page.selectOption("#interface", "custom");
    await page.setInputFiles("#upload", "examples/detection.yaml");
    await page.waitForSelector("#routes input");
    assert.equal(await page.locator("#routes input").count(), 2);
    await page.click("#manual summary");
    await page.fill("#routePath", "/info");
    await page.fill("#routeExample", '{"version":"demo"}');
    await page.click("#addRoute");
    await page.waitForSelector("#routes > div:nth-child(3)");
    assert.equal(await page.locator("#routes input:checked").count(), 3);
    await page.locator("#routes input").last().uncheck();
    await page.fill("#count", "2");
    await page.click('#vramPicks button[data-vram="4096"]');
    assert.equal(await page.inputValue("#vram"), "4096");
    await page.fill("#ram", "2048");
    await page.fill("#cpu", "2");
    await page.click("#save");
    await page.waitForSelector("#rows .item:nth-child(2)");
    const action = async (index, name) => {
      const row = page.locator("#rows .item").nth(index);
      const b = row.getByRole("button", { name, exact: true });
      if (!(await b.isVisible())) await row.locator(".rowMore summary").click();
      await b.click();
    };
    await action(0, "Start");
    await action(1, "Start");
    await page.waitForFunction(
      () => document.querySelectorAll("#rows .tag.ready").length === 2,
    );
    if (process.env.DOC_SCREENSHOTS === "1") {
      await go("overview");
      // Allow a few synthetic telemetry polls so SVG sparklines display a realistic curve.
      await page.waitForTimeout(3200);
      await page.waitForSelector("#allocations .allocBar", {
        state: "attached",
      });
      await page.screenshot({
        path: "docs/images/dashboard.png",
        fullPage: true,
      });
    }
    await page.selectOption("#theme", "dark");
    if (process.env.DOC_SCREENSHOTS === "1")
      await page.screenshot({
        path: "docs/images/dashboard-dark.png",
        fullPage: true,
      });
    assert.deepEqual(await page.evaluate(() => Object.keys(localStorage)), [
      "serveshiftai.theme",
    ]);
    await go("services");
    await action(0, "API");
    assert.equal(
      await page.textContent("#endpoint"),
      "http://127.0.0.1:" + process.env.TEST_PORT + "/v1/chat/completions",
    );
    await page.click("#execute");
    await page
      .locator("#apiError")
      .getByText(/Authorize/)
      .waitFor();
    await page.fill("#gatewayKey", "bad-credential");
    await page.click("#authorize");
    await page.getByText(/Authorization failed/).waitFor();
    await page.fill("#gatewayKey", process.env.TEST_API);
    await page.click("#authorize");
    await page.waitForSelector("#authorized");
    if (process.env.DOC_SCREENSHOTS === "1")
      await page
        .locator("#apiExplorer")
        .screenshot({ path: "docs/images/explorer.png" });
    const downloadPromise = page.waitForEvent("download");
    await page.click("#downloadSchema");
    const file = await downloadPromise;
    const doc = JSON.parse(
      require("fs").readFileSync(await file.path(), "utf8"),
    );
    assert.equal(doc.openapi, "3.0.3");
    assert(doc.paths["/v1/chat/completions"]);
    assert.equal(
      doc.servers[0].url,
      "http://127.0.0.1:" + process.env.TEST_PORT,
    );
    assert(!JSON.stringify(doc).includes(process.env.TEST_API));
    await page.click("#execute");
    await page
      .locator("#responseBody")
      .getByText(/Synthetic response/)
      .waitFor();
    assert((await page.textContent("#responseStatus")).includes("HTTP 200"));
    assert(
      !(await page.textContent("#curlText")).includes(process.env.TEST_API),
    );
    const messages = [
      { role: "system", content: "Keep this instruction" },
      { role: "user", content: "first" },
      { role: "assistant", content: "answer" },
      { role: "user", content: "follow up" },
    ];
    await page.locator("#rawBodyWrap summary").click();
    await page.fill(
      "#payload",
      JSON.stringify({ model: "demo-chat", messages, temperature: 0.2 }),
    );
    assert.equal(await page.inputValue("#gChatPrompt"), "follow up");
    await page.check("#gChatStream");
    await page.fill("#gChatTokens", "100");
    await page.fill("#gChatPrompt", "edited");
    messages.at(-1).content = "edited";
    assert.deepEqual(JSON.parse(await page.inputValue("#payload")), {
      model: "demo-chat",
      messages,
      temperature: 0.2,
      stream: true,
      max_tokens: 100,
    });
    messages.at(-1).content = [{ type: "text", text: "structured" }];
    await page.fill(
      "#payload",
      JSON.stringify({ model: "demo-chat", messages }),
    );
    assert(await page.isDisabled("#gChatPrompt"));
    await page.check("#gChatStream");
    assert.deepEqual(
      JSON.parse(await page.inputValue("#payload")).messages,
      messages,
    );
    await page.fill("#payload", "{");
    await page.uncheck("#gChatStream");
    assert.equal(await page.inputValue("#payload"), "{");
    await page.selectOption("#operation", "2");
    await page.click("#execute");
    await page
      .locator("#responseBody")
      .getByText(/demo-chat/)
      .waitFor();
    await page.click("#forget");
    await page.waitForSelector("#gatewayKey");
    await page.click("#exitApi");
    await action(1, "API");
    await page.fill("#gatewayKey", process.env.TEST_API);
    await page.click("#authorize");
    await page.waitForSelector("#authorized");
    await page.click("#execute");
    await page
      .locator("#responseBody")
      .getByText(/bicycle/)
      .waitFor();
    await page.selectOption("#operation", "1");
    await page.fill("#parameters input[data-kind=path]", "job-3");
    assert(
      (await page.textContent("#endpoint")).endsWith(
        "/services/vision/jobs/job-3",
      ),
    );
    await page.click("#execute");
    await page.locator("#responseBody").getByText(/ready/).waitFor();
    await page.click("#exitApi");
    await action(0, "Chat");
    await page.fill("#clientKey", process.env.TEST_API);
    await page.fill("#prompt", "Test this model.");
    await page.click("#sendChat");
    await page.getByText("Synthetic response from the local mock.").waitFor();
    await page.click("#closeChat");
    await page.waitForFunction(
      () => document.getElementById("clientKey").value === "",
    );
    await action(1, "Test");
    await page.getByText(/Mock ready/).waitFor();
    await action(1, "Stop");
    await page
      .locator("#rows")
      .getByText("disabled", { exact: true })
      .waitFor();
    await action(1, "Auto");
    await page.waitForSelector("#rows .tag.cold");
    await action(0, "Drain");
    await page.waitForFunction(
      () => document.querySelectorAll("#rows .tag.cold").length === 2,
    );
    await page.setViewportSize({ width: 390, height: 820 });
    assert(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth,
      ),
    );
    await action(1, "Edit");
    assert.equal(await page.locator("#routes input:checked").count(), 2);
    assert(
      await page.evaluate(
        () =>
          document.querySelector(".formbody").scrollWidth <=
          document.querySelector(".formbody").clientWidth,
      ),
    );
    page.once("dialog", (d) => d.accept());
    await page.click("#remove");
    await page.waitForFunction(
      () => document.querySelectorAll("#rows .item").length === 1,
    );
    await page.click(".workersBox summary");
    await page.click("#newWorker");
    await page.fill('[name="id"]', "grid");
    await page.fill('[name="name"]', "Idle grid");
    await page.fill("#idleDelay", "0.25");
    await page.check("#preemptible");
    assert(!(await page.isChecked('[name="enabled"]')));
    await page.click("#save");
    const workers = page.locator("#jobs");
    await workers.getByText("Resume", { exact: true }).click();
    await workers.getByText("Running", { exact: true }).waitFor();
    await workers.getByText("Pause", { exact: true }).click();
    await workers.getByText("Paused", { exact: true }).waitFor();
    assert(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth,
      ),
    );
    await page.click("#add");
    await page.fill("[name=id]", "wan");
    await page.fill("[name=name]", "Video server");
    await page.selectOption("#interface", "comfy");
    assert.equal(await page.inputValue("[name=backend]"), "http");
    assert.equal(
      await page.inputValue("[name=readiness]"),
      "/api/system_stats",
    );
    await page.click("#save");
    await page.getByRole("button", { name: "Video", exact: true }).click();
    await page.fill("#narration", "sample");
    await page.selectOption("#frames", "97");
    await page.selectOption("#resolution", "768");
    const workflow = JSON.parse(await page.inputValue("#payload")).prompt;
    assert.equal(workflow["10"].inputs.text, "sample");
    assert.equal(workflow["10"].inputs.frames, 97);
    assert.equal(workflow["6"].inputs.length, 97);
    assert.equal(workflow["6"].inputs.width, 768);
    await page.fill("#gatewayKey", process.env.TEST_API);
    await page.click("#authorize");
    await page.waitForSelector("#renders");
    assert.equal(await page.inputValue("#narration"), "sample");
    await page.waitForFunction(
      () =>
        document.getElementById("renderNote").textContent === "No renders yet.",
    );
    assert(
      await page.evaluate(
        () =>
          document.querySelector(".apiBody").scrollWidth <=
          document.querySelector(".apiBody").clientWidth,
      ),
    );
    await page.click("#exitApi");
    await page.click("#add");
    await page.click('#presetButtons button[data-preset="comfy"]');
    await page.click('#presetButtons button[data-preset="speech"]');
    assert.equal(await page.inputValue("[name=queue_ms]"), "30000");
    assert.equal(await page.inputValue("#interface"), "speech");
    assert.equal(await page.inputValue("[name=backend]"), "http");
    assert.equal(await page.inputValue("[name=aliases]"), "makham-tts");
    assert.equal(await page.inputValue("[name=model]"), "makham-tts");
    await page.click("#save");
    await page.click("#add");
    await page.click('#presetButtons button[data-preset="detection"]');
    assert.equal(await page.inputValue("#interface"), "detection");
    assert.equal(await page.inputValue("[name=backend]"), "http");
    await page.click("#save");
    await page.waitForSelector("#rows .item:nth-child(4)");
    await page.waitForSelector("#serviceFilter", { state: "visible" });
    await action(2, "API");
    assert((await page.textContent("#endpoint")).endsWith("/v1/audio/speech"));
    await page.waitForSelector("#guidedSpeech", { state: "visible" });
    await page.fill("#gSpeechText", "Hello ServeShiftAI");
    assert.equal(
      JSON.parse(await page.inputValue("#payload")).input,
      "Hello ServeShiftAI",
    );
    await page.click("#exitApi");
    await page.waitForFunction(
      () => document.getElementById("gSpeechText").value === "",
    );
    await action(3, "API");
    assert((await page.textContent("#endpoint")).endsWith("/v1/detections"));
    await page.waitForSelector("#detectHelper", { state: "visible" });
    await page.setInputFiles("#detectFile", {
      name: "wrong.txt",
      mimeType: "text/plain",
      buffer: Buffer.from("test"),
    });
    assert.equal(
      await page.locator("#apiForm").evaluate((el) => el.checkValidity()),
      false,
    );
    await page.click("#resetRequest");
    assert.equal(
      await page.locator("#apiForm").evaluate((el) => el.checkValidity()),
      true,
    );
    assert(
      await page.evaluate(
        () =>
          document.querySelector(".apiBody").scrollWidth <=
          document.querySelector(".apiBody").clientWidth,
      ),
    );
    await page.click("#exitApi");
    const { keyframe } = require("../examples/video/wan_keyframe.json");
    await page.route("**/comfy/wan/workflow", (route) =>
      route.fulfill({
        json: {
          builtin_wan: false,
          workflow: { ...keyframe, name: "Wan 2.2 · Thai narration" },
          prompt: keyframe.graph,
        },
      }),
    );
    await page.getByRole("button", { name: "Video", exact: true }).click();
    await page.fill("#gatewayKey", process.env.TEST_API);
    await page.click("#authorize");
    await page.waitForSelector("#workflowFields");
    await page.fill('#workflowFields [data-node="4"]', "A lighthouse");
    await page.selectOption('#workflowFields [data-field="width"]', "416");
    const edited = JSON.parse(await page.inputValue("#payload")).prompt;
    assert.equal(edited["4"].inputs.text, "A lighthouse");
    assert.equal(edited["6"].inputs.height, 256);
    assert.deepEqual(edited["10"], keyframe.graph["10"]);
    assert(await page.isDisabled('#workflowFields [data-field="height"]'));
    assert(await page.locator("#payload").evaluate((el) => el.readOnly));
    assert(await page.isHidden("#studio"));
    await page.click("#exitApi");
    await go("settings");
    await page.click("#upgrade");
    await page.waitForSelector("#setup");
    await page.click("#setupBack");
    await page.waitForSelector("#console");
    const base = "http://127.0.0.1:" + process.env.TEST_PORT + "/";
    const response = await page.request.post(base + "admin/setup/invite", {
      headers: { Authorization: "Bearer " + process.env.TEST_ADMIN },
    });
    assert(response.ok());
    const { ticket } = await response.json();
    await page.evaluate((value) => {
      location.hash = "setup=" + value;
    }, ticket);
    await page.waitForSelector("#setup");
    assert.equal(page.url(), base);
    assert(await page.isHidden("#setupBack"));
    assert(await page.isHidden("#login"));
    assert.equal(await page.inputValue("#setupName"), "");
    const ownerPassword = require("node:crypto")
      .randomBytes(18)
      .toString("hex");
    await page.fill("#setupName", "owner");
    await page.fill("#setupPassword", ownerPassword);
    await page.fill("#setupRepeat", ownerPassword);
    await page.click("#setupSubmit");
    await page.waitForSelector("#overview");
    await go("settings");
    assert(await page.isHidden("#upgrade"));
    assert(await page.isVisible("#personal"));
    await page.click("#accounts");
    await page.getByText("Installation admin", { exact: false }).waitFor();
    await page.click("#manageClose");
    await page.click("#lock");
    await page.waitForSelector("#login");
    await page.waitForSelector("html[data-theme=dark]");
    console.log("browser checks passed");
  } finally {
    await b.close();
  }
})();
