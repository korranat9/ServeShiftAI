const { chromium } = require("playwright-core");
const assert = require("node:assert/strict");
const crypto = require("node:crypto");

(async () => {
  const browser = await chromium.launch({ channel: "chrome", headless: true });
  try {
    const page = await browser.newPage({
      viewport: { width: 390, height: 850 },
    });
    page.setDefaultTimeout(9000);
    const name = "admin",
      password = crypto.randomBytes(22).toString("hex");
    await page.goto("http://localhost:" + process.env.TEST_PORT);
    await page.waitForSelector("#setup");
    assert(await page.isHidden("#login"));
    assert(
      await page.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth,
      ),
    );
    await page.fill("#setupName", name);
    await page.fill("#setupPassword", password);
    await page.fill("#setupRepeat", password + "no");
    await page.click("#setupSubmit");
    await page.waitForSelector("#setupError:not(:empty)");
    await page.fill("#setupRepeat", password);
    await page.click("#setupSubmit");
    await page.waitForSelector("#console");
    await page.click('nav a[href="#services"]');
    const row = page.locator("#rows .item").first();
    await row.getByRole("button", { name: "API", exact: true }).click();
    assert(await page.isHidden("#gatewayKey"));
    await page.click("#execute");
    await page
      .locator("#responseBody")
      .getByText(/Synthetic response/)
      .waitFor();
    assert(!(await page.textContent("#curlText")).includes("ssa_"));
    await page.click("#exitApi");
    await row.getByRole("button", { name: "Chat", exact: true }).click();
    assert(await page.isHidden("#clientKey"));
    await page.fill("#prompt", "Hello");
    await page.click("#sendChat");
    await page
      .locator("#answer")
      .getByText(/Synthetic response/)
      .waitFor();
    await page.click("#closeChat");
    await page.click("#lock");
    await page.waitForSelector("#login");
    assert(await page.isHidden("#setup"));
    await page.fill("#loginName", name);
    await page.fill("#loginPassword", password);
    await page.click("#signIn button.primary");
    await page.waitForSelector("#console");
    console.log(
      "First-run setup, session API explorer, chat and sign-in passed",
    );
  } finally {
    await browser.close();
  }
})().catch((e) => {
  console.error(e.message);
  process.exitCode = 1;
});
