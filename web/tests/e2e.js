// end to end test of the analyst page, run it against a throwaway database, see the notes in the README comment below.
// needs: engine and web app running, Playwright (npm i -D playwright pg, then npx playwright install chromium), one analyst and one viewer account.
const { chromium, request } = require("playwright");
// database client, used to seed and to check what the page stored.
const { Client } = require("pg");

// address of the web app, the dev server uses 3001 so the web app is started on 3200 when the engine owns 3001.
const BASE = process.env.E2E_BASE || "http://localhost:3200";
// address of the engine.
const ENGINE = process.env.E2E_ENGINE || "http://127.0.0.1:3001";
// the engine key and the database address come from the same variables the engine uses.
const { API_KEY, DATABASE_URL } = process.env;
// the two accounts made with the add-analyst command.
const ANALYST = {
  user: process.env.E2E_ANALYST_USER,
  pass: process.env.E2E_ANALYST_PASS,
};
// the read only account.
const VIEWER = {
  user: process.env.E2E_VIEWER_USER,
  pass: process.env.E2E_VIEWER_PASS,
};

// stop early with a clear message when something is missing.
if (
  ![
    API_KEY,
    DATABASE_URL,
    ANALYST.user,
    ANALYST.pass,
    VIEWER.user,
    VIEWER.pass,
  ].every(Boolean)
) {
  // list what is needed.
  console.error(
    "set API_KEY, DATABASE_URL, E2E_ANALYST_USER, E2E_ANALYST_PASS, E2E_VIEWER_USER, E2E_VIEWER_PASS",
  );
  process.exit(1);
}

// prints PASS or FAIL and makes the exit code non zero on a failure.
const ok = (condition, message) => {
  // one line per check.
  console.log((condition ? "PASS " : "FAIL ") + message);
  // remember the failure.
  if (!condition) process.exitCode = 1;
};

// a random number from 1 to 250, used to keep device and IP values unique per run.
const rand = () => 1 + Math.floor(Math.random() * 250);

(async () => {
  // connect to the database.
  const db = new Client({ connectionString: DATABASE_URL });
  await db.connect();
  // runs a query and returns the rows.
  const q = async (text, params) => (await db.query(text, params)).rows;
  // the browser.
  const browser = await chromium.launch();
  try {
    // the test needs a clean case list, so it refuses to run next to real cases.
    const [{ n }] = await q(
      "select count(*)::int as n from cases where status = 'open'",
    );
    if (n !== 0)
      throw new Error(
        `the database has ${n} open cases, use an empty throwaway database`,
      );

    // four transactions from a brand new account, the first with script payloads in the user id and the city.
    const run = Date.now();
    const users = [
      "<img src=x onerror=window.__xss=1>",
      "plain-user-b",
      "plain-user-c",
      "plain-user-d",
    ];
    for (const [i, user] of users.entries()) {
      // the current time, the server rejects old timestamps.
      const now = Math.floor(Date.now() / 1000);
      // an account created one second before paying scores 40 or more, so a review case opens.
      const res = await fetch(`${ENGINE}/v1/evaluate`, {
        method: "POST",
        headers: { "x-api-key": API_KEY, "content-type": "application/json" },
        body: JSON.stringify({
          event_id: `e2e-${run}-${i}`,
          user_id: `${user}-${run}`,
          timestamp: now,
          amount: 50,
          device_id: `e2e-dev-${run}-${i}`,
          ip: `10.${rand()}.${rand()}.${i + 1}`,
          signup_time: now - 1,
          city: i === 0 ? "<script>window.__xss=2</script>" : "Dhaka",
        }),
      });
      // the decision of the engine.
      const decision = await res.json();
      // the seed only works when the outcome is review.
      if (decision.outcome !== "review")
        throw new Error(`seed event ${i} gave ${JSON.stringify(decision)}`);
    }
    // wait for the background recorder to write the cases.
    for (let tries = 0; tries < 20; tries++) {
      // the cases written so far.
      const [{ c }] = await q(
        "select count(*)::int as c from cases where status = 'open'",
      );
      // all four are there.
      if (c === 4) break;
      // wait a moment.
      await new Promise((r) => setTimeout(r, 250));
    }
    ok(
      (await q("select 1 from cases where status = 'open'")).length === 4,
      "seeded 4 open review cases",
    );

    // a clean browser session.
    const ctx = await browser.newContext();
    const page = await ctx.newPage();
    // counts browser dialogs, an injected alert() would show up here.
    let dialogs = 0;
    page.on("dialog", (d) => {
      dialogs++;
      d.dismiss();
    });

    // 1 no login goes to the login page.
    await page.goto(BASE + "/cases");
    ok(
      page.url().endsWith("/login"),
      "unauthenticated /cases redirects to /login",
    );
    // 2 a wrong password.
    await page.fill("input[name=username]", ANALYST.user);
    await page.fill("input[name=password]", "wrongpassword99");
    await page.click("button[type=submit]");
    await page.waitForSelector(".notice");
    ok(
      (await page.textContent(".notice")).includes(
        "Wrong username or password",
      ),
      "wrong password shows a notice",
    );
    ok(
      !(await page.content()).includes(API_KEY),
      "engine API key is not in the page",
    );

    // 3 the read only account.
    await page.fill("input[name=username]", VIEWER.user);
    await page.fill("input[name=password]", VIEWER.pass);
    await page.click("button[type=submit]");
    await page.waitForURL("**/cases");
    const html = await page.content();
    ok(
      (await page.locator("section.card").count()) === 4,
      "viewer sees 4 open cases",
    );
    ok(
      (await page.locator("button.fraud").count()) === 0,
      "viewer has no verdict buttons",
    );
    ok(html.includes("Read only account"), "viewer sees the read only text");
    // script payloads must stay text.
    ok(
      html.includes("&lt;img src=x onerror=window.__xss=1&gt;"),
      "user id is shown escaped in the HTML",
    );
    ok(!html.includes("<img src=x"), "no raw img tag from the payload");
    ok(
      (await page.locator("main img").count()) === 0,
      "no img element was created",
    );
    ok(
      (await page.evaluate(() => window.__xss)) === undefined,
      "payload did not run",
    );
    ok(
      (await page.locator("main").innerText()).includes(
        "<script>window.__xss=2</script>",
      ),
      "city payload is visible as plain text",
    );
    // cookie flags.
    const cookie = (await ctx.cookies()).find((c) => c.name === "session");
    ok(
      cookie && cookie.httpOnly && cookie.sameSite === "Strict",
      `session cookie httpOnly=${cookie?.httpOnly} sameSite=${cookie?.sameSite} secure=${cookie?.secure}`,
    );
    ok(
      (await page.evaluate(() => document.cookie.includes("session"))) ===
        false,
      "script cannot read the cookie",
    );
    // response headers.
    const res = await page.goto(BASE + "/cases");
    const h = res.headers();
    ok(
      h["x-frame-options"] === "DENY" &&
        h["content-security-policy"].includes("frame-ancestors 'none'") &&
        !h["x-powered-by"],
      "security headers present, no x-powered-by",
    );
    // logout.
    await page.click("button[type=submit].ghost");
    await page.waitForURL("**/login");
    ok(
      (await ctx.cookies()).find((c) => c.name === "session") === undefined,
      "logout removes the cookie",
    );
    await page.goto(BASE + "/cases");
    ok(
      page.url().endsWith("/login"),
      "after logout /cases needs a login again",
    );

    // 4 the analyst account.
    await page.fill("input[name=username]", ANALYST.user);
    await page.fill("input[name=password]", ANALYST.pass);
    await page.click("button[type=submit]");
    await page.waitForURL("**/cases");
    ok(
      (await page.locator("button.fraud").count()) === 4,
      "analyst sees verdict buttons",
    );

    // forged cross site request: record a real submit, reopen the case, replay it with a foreign Origin.
    let rec = null;
    page.on("request", (r) => {
      // keep the first Server Action request.
      if (r.method() === "POST" && r.url().includes("/cases") && !rec)
        rec = { headers: r.headers(), body: r.postDataBuffer() };
    });
    const card = page.locator("section.card").nth(2);
    const caseId = Number(
      (await card.locator("b").first().textContent()).replace("Case ", ""),
    );
    await card.locator("input[name=note]").fill("recorded");
    await card.locator("button.fraud").click();
    await page.waitForLoadState("networkidle");
    ok(
      rec && rec.headers["next-action"],
      "recorded a real Server Action request",
    );
    // put the case back to open so the replays have something to close.
    const reopen = async () => {
      // remove the verdict and open the case again.
      await q("delete from verdicts where case_id = $1", [caseId]);
      await q("update cases set status = 'open' where case_id = $1", [caseId]);
    };
    await reopen();
    // the recorded headers plus the session cookie, without the length and host that belong to the old request.
    const hdr = {
      ...rec.headers,
      cookie: (await ctx.cookies())
        .map((c) => `${c.name}=${c.value}`)
        .join("; "),
    };
    delete hdr["content-length"];
    delete hdr.host;
    const api = await request.newContext();
    const status = async () =>
      (await q("select status from cases where case_id = $1", [caseId]))[0]
        .status;
    // the replay with a foreign Origin must be refused.
    const forged = await api.post(BASE + "/cases", {
      data: rec.body,
      headers: { ...hdr, origin: "http://evil.example" },
      maxRedirects: 0,
    });
    ok(
      (await status()) === "open",
      `forged request (foreign Origin) did not close case ${caseId}, status ${forged.status()}`,
    );
    // the same replay with the real Origin is the control and must work.
    const control = await api.post(BASE + "/cases", {
      data: rec.body,
      headers: { ...hdr, origin: BASE },
      maxRedirects: 0,
    });
    ok(
      (await status()) === "closed",
      `replay with the real Origin is accepted, status ${control.status()}`,
    );
    await reopen();
    await page.goto(BASE + "/cases");

    // 5 a real click with a note.
    const first = page.locator("section.card").first();
    const firstId = Number(
      (await first.locator("b").first().textContent()).replace("Case ", ""),
    );
    await first.locator("input[name=note]").fill("seen this card before");
    await first.locator("button.fraud").click();
    await page.waitForTimeout(1500);
    const [verdict] = await q(
      "select verdict || '/' || coalesce(note, '') as v from verdicts where case_id = $1",
      [firstId],
    );
    ok(
      verdict?.v === "fraud/seen this card before",
      "click on Fraud stored verdict and note",
    );
    const [who] = await q(
      "select a.username from verdicts v join analysts a using (analyst_id) where v.case_id = $1",
      [firstId],
    );
    ok(who?.username === ANALYST.user, "verdict stored with the analyst");
    ok(
      (await page.locator("section.card").count()) === 3,
      "closed case left the list",
    );
    // a false alarm on the next card.
    await page
      .locator("section.card")
      .first()
      .locator('button:has-text("False alarm")')
      .click();
    await page.waitForTimeout(1500);
    ok(
      (await page.locator("section.card").count()) === 2,
      "false alarm closed another case",
    );
    // a stale page: the case is closed elsewhere, then the button is pressed.
    const lastId = Number(
      (await page.locator("section.card b").first().textContent()).replace(
        "Case ",
        "",
      ),
    );
    await q("update cases set status = 'closed' where case_id = $1", [lastId]);
    await page.locator("section.card").first().locator("button.fraud").click();
    await page.waitForSelector(".notice", { timeout: 5000 });
    ok(
      (await page.textContent(".notice")).includes("already closed"),
      "a case closed meanwhile shows a notice",
    );
    // a made up notice text in the address must not be shown.
    await page.goto(BASE + "/cases?notice=<b>hi</b>");
    ok(
      (await page.locator(".notice").count()) === 0,
      "unknown notice text from the address is ignored",
    );
    ok(dialogs === 0, "no browser dialog appeared during the whole run");
  } catch (error) {
    // any unexpected problem counts as a failure.
    console.error("FAIL " + error.message);
    process.exitCode = 1;
  } finally {
    // leave no open cases behind, so the next run starts clean.
    await q("update cases set status = 'closed' where status = 'open'").catch(
      () => {},
    );
    await browser.close();
    await db.end();
  }
})();
