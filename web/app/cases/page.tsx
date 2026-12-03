// moves the visitor to another page.
import { redirect } from "next/navigation";
// the engine calls and the case type.
import { listCases, me } from "@/lib/engine";
// reads the session cookie.
import { getToken } from "@/lib/session";
// the two functions that handle the forms.
import { logoutAction, verdictAction } from "./actions";

// the list changes all the time, so it is never built in advance.
export const dynamic = "force-dynamic";

// cases shown on one page, the same number the engine is asked for.
const PAGE_SIZE = 50;

// the texts for the notices, only these exact keys are used.
const NOTICES: Record<string, string> = {
  closed: "That case was already closed or does not exist.",
  forbidden: "Your role may not give verdicts.",
  invalid: "The request was not valid.",
  down: "The engine did not answer, try again.",
};

// writes a unix time in seconds as a date, a value that cannot be a date shows as unknown.
function formatTime(seconds: number): string {
  // a date from milliseconds.
  const date = new Date(seconds * 1000);
  // a date out of range would make toISOString fail and break the page.
  if (Number.isNaN(date.getTime())) return "unknown";
  // year, month, day, hour, minute and second.
  return `${date.toISOString().slice(0, 19).replace("T", " ")} UTC`;
}

// the page with the open cases.
export default async function CasesPage({
  searchParams,
}: {
  searchParams: Promise<{ after?: string; notice?: string }>;
}) {
  // no cookie means no login.
  const token = await getToken();
  // back to the login page.
  if (!token) redirect("/login");
  // the engine decides whether the session is still good and what the role is.
  const who = await me(token);
  // an ended session goes back to the login page.
  if (!who) redirect("/login?error=expired");
  // the query of the address.
  const query = await searchParams;
  // the case number to continue after, anything that is not a positive whole number means the start.
  const afterNumber = Number(query.after);
  // the checked value.
  const after =
    Number.isSafeInteger(afterNumber) && afterNumber > 0 ? afterNumber : 0;
  // the notice, only known keys give a text.
  const notice =
    query.notice && Object.hasOwn(NOTICES, query.notice)
      ? NOTICES[query.notice]
      : null;
  // one page of cases.
  const cases = await listCases(token, after);
  // a failed read goes back to the login page.
  if (!cases) redirect("/login?error=expired");
  // React writes every value below as plain text, so nothing from a transaction can run as a script.
  return (
    <main>
      <header className="bar">
        <div>
          <h1 style={{ color: "#fff" }}>Open Cases</h1>
          <span className="muted" style={{ color: "#fff" }}>
            {who.username[0].toUpperCase() + who.username.slice(1)}, Role -{" "}
            {who.role[0].toUpperCase() + who.role.slice(1)}
          </span>
        </div>
        <form action={logoutAction}>
          <button type="submit" className="ghost logout">
            Log out
          </button>
        </form>
      </header>
      {notice && <p className="notice">{notice}</p>}
      {cases.length === 0 && <p className="muted">No open cases.</p>}
      {cases.map((c) => (
        <section className="card" key={c.case_id}>
          <div className="row">
            <b>Case -{c.case_id}</b>
            <span
              className={`badge ${c.outcome === "block" ? "block" : "review"}`}
            >
              {c.outcome[0].toUpperCase() + c.outcome.slice(1)} - Score:
              {c.score}
            </span>
          </div>
          <div className="facts">
            <div>
              <span>User</span>
              <b>{c.user_id}</b>
            </div>
            <div>
              <span>Device</span>
              <b>{c.device_id}</b>
            </div>
            <div>
              <span>IP</span>
              <b>{c.ip}</b>
            </div>
            <div>
              <span>City</span>
              <b>{c.city ?? "not sent"}</b>
            </div>
            <div>
              <span>Amount</span>
              <b>{c.amount.toFixed(2)}</b>
            </div>
            <div>
              <span>Time</span>
              <b>{formatTime(c.event_time)}</b>
            </div>
          </div>
          <ul className="reasons">
            {c.reasons.map((reason, index) => (
              <li key={index}>{reason}</li>
            ))}
          </ul>
          {who.role === "analyst" ? (
            <form action={verdictAction} className="verdict">
              <input type="hidden" name="case_id" value={c.case_id} />
              <input type="hidden" name="after" value={after} />
              <input
                type="text"
                name="note"
                maxLength={500}
                placeholder="Note (optional)"
              />
              <button
                type="submit"
                name="verdict"
                value="fraud"
                className="fraud"
              >
                Fraud
              </button>
              <button
                type="submit"
                name="verdict"
                value="false_alarm"
                className="false_alarm"
              >
                False alarm
              </button>
              {c.outcome === "block" && (
                <button
                  type="submit"
                  name="verdict"
                  value="unblock"
                  className="unblock"
                >
                  Unblock
                </button>
              )}
            </form>
          ) : (
            <p className="muted">
              Read only account, verdicts are not available.
            </p>
          )}
        </section>
      ))}
      <div className="pager">
        {cases.length === PAGE_SIZE && (
          <a href={`/cases?after=${cases[cases.length - 1].case_id}`}>
            Next page
          </a>
        )}
      </div>
    </main>
  );
}
