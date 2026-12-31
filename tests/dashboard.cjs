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
      await page.route("**/admin/status", async (route) => {
        const response = await route.fetch();
        const json = await response.json();
        json.host = {
          sampled_ms: Date.now(),
          threads: 24,
          cpu_percent: 18,
          ram_total_mib: 65536,
          ram_available_mib: 51200,
          gpus: ["gpu-a", "gpu-b"].map((id, i) => ({
            id,
            name: "Example GPU",
            total_mib: 16384,
            free_mib: 14336 + i * 1024,
            utilization: 8 - i * 6,
            temperature: 42 - i * 3,
            fan: 30,
            watts: 23 - i * 5,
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
    await page.fill("#secret", process.env.TEST_ADMIN);
    await page.click("#access button");
    await page.waitForSelector("#rows .item");

    await page.waitForSelector("#meters progress");
    await page.click("#resources");
    await page.click("#detect");
    assert(await page.isChecked("#live"));
    await page.click("#closeLimits");
    await page.click("#resources");
    await page.click("#budgetForm button.primary");
    await page.waitForSelector("#limits", { state: "hidden" });
    await page.click("#add");
    await page.fill("[name=id]", "vision");
    await page.fill("[name=name]", "Object detection");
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
    await page.fill("#vram", "4096");
    await page.fill("#ram", "2048");
    await page.fill("#cpu", "2");
    await page.click("#save");
    await page.waitForSelector("#rows .item:nth-child(2)");
    const action = (index, name) =>
      page
        .locator("#rows .item")
        .nth(index)
        .getByRole("button", { name, exact: true })
        .click();
    await action(0, "Start");
    await action(1, "Start");
    await page.waitForFunction(
      () => document.querySelectorAll(".tag.ready").length === 2,
    );
    if (process.env.DOC_SCREENSHOTS === "1")
      await page.screenshot({
        path: "docs/images/dashboard.png",
        fullPage: true,
      });
    await page.selectOption("#theme", "dark");
    if (process.env.DOC_SCREENSHOTS === "1")
      await page.screenshot({
        path: "docs/images/dashboard-dark.png",
        fullPage: true,
      });
    assert.deepEqual(await page.evaluate(() => Object.keys(localStorage)), [
      "serveshiftai.theme",
    ]);
    await action(1, "Test");
    await page.getByText(/Mock ready/).waitFor();
    await action(1, "Stop");
    await page.getByText("disabled", { exact: true }).waitFor();
    await action(1, "Auto");
    await page.waitForSelector(".tag.cold");
    await action(0, "Drain");
    await page.waitForFunction(
      () => document.querySelectorAll(".tag.cold").length === 2,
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
    await page.click("#lock");
    await page.waitForSelector("#login");
    await page.waitForSelector("html[data-theme=dark]");
    console.log("browser checks passed");
  } finally {
    await b.close();
  }
})();
