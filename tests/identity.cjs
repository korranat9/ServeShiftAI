// Uses an isolated virtual authenticator. No operating system credentials.
const { chromium } = require("playwright-core"),
  assert = require("node:assert/strict"),
  crypto = require("node:crypto");
(async () => {
  const port = process.env.TEST_PORT;
  const base = "http://localhost:" + port;
  const admin = process.env.TEST_ADMIN;
  const name = "probe-" + crypto.randomBytes(5).toString("hex");
  const password = crypto.randomBytes(20).toString("hex");
  async function post(path, body, key = admin) {
    const res = await fetch("http://127.0.0.1:" + port + path, {
      method: "POST",
      headers: {
        Authorization: "Bearer " + key,
        "Content-Type": "application/json",
      },
      body: JSON.stringify(body),
    });
    assert.equal(res.status, 200, path);
    return res.json();
  }
  const b = await chromium.launch({ channel: "chrome", headless: true });
  try {
    const p = await b.newPage();
    p.setDefaultTimeout(8500);
    const c = await p.context().newCDPSession(p);
    await c.send("WebAuthn.enable");
    await c.send("WebAuthn.addVirtualAuthenticator", {
      options: {
        protocol: "ctap2",
        transport: "internal",
        hasResidentKey: true,
        hasUserVerification: true,
        isUserVerified: true,
        automaticPresenceSimulation: true,
      },
    });
    await post("/admin/accounts", { action: "create", name, role: "client" });
    await post("/admin/accounts", { action: "password", name, password });
    await post("/admin/grants", { action: "limit", name, services: ["demo"] });
    await p.goto(base);
    await p.fill("#loginName", name);
    await p.fill("#loginPassword", password);
    await p.click("#signIn button.primary");
    await p.waitForSelector("#console");
    await p.click('nav a[href="#settings"]');
    await p.click("#personal");
    await p.click("#issuePersonal");
    await p.waitForSelector("#personalSecret");
    assert((await p.inputValue("#personalSecret")).startsWith("ssa_"));
    p.on("dialog", (d) => d.accept());
    await p.getByRole("button", { name: "Revoke", exact: true }).click();
    await p.waitForSelector("#personalKeys button", { state: "detached" });
    await p.fill("#currentPassword", password);
    await p.click("#registerPasskey");
    await p.waitForSelector("#login");
    await p.fill("#loginName", name);
    await p.click("#usePasskey");
    await p.waitForSelector("#console");
    await p.click('nav a[href="#settings"]');
    await p.click("#personal");
    await p.getByText("Remove passkey", { exact: true }).waitFor();
    await p.fill("#currentPassword", password);
    await p.click("#toggleOtp");
    await p.waitForSelector("#otpSeed");
    await p.waitForFunction(
      () => document.querySelector("#otpImage").naturalWidth > 0,
    );
    console.log(
      "Personal keys, password, virtual passkey registration and authentication, and TOTP enrollment screen passed",
    );
  } finally {
    await b.close();
    await post("/admin/accounts", { action: "delete", name });
  }
})().catch((e) => {
  console.error(e.message);
  process.exitCode = 1;
});
