// this file can only be used on the server, the build fails if a browser component imports it.
import "server-only";

// where the engine runs and the key that proves this app may talk to it.
const BASE = process.env.ENGINE_URL ?? "http://127.0.0.1:3001";
const API_KEY = process.env.ENGINE_API_KEY ?? "";

// longest wait for the engine, in milliseconds.
const TIMEOUT_MS = 5000;

// what an analyst may do.
export type Role = "viewer" | "analyst";

// one open case as the engine sends it.
export type CaseRow = {
  case_id: number;
  event_id: string;
  user_id: string;
  device_id: string;
  ip: string;
  amount: number;
  city: string | null;
  event_time: number;
  outcome: string;
  score: number;
  reasons: string[];
};

// the possible results of a login attempt.
export type LoginResult =
  | { kind: "ok"; token: string; maxAge: number }
  | { kind: "bad" }
  | { kind: "busy" }
  | { kind: "down" };

// the possible results of a verdict.
export type VerdictResult =
  | "ok"
  | "closed"
  | "forbidden"
  | "invalid"
  | "login"
  | "down";

// sends one request to the engine with the API key and, when there is one, the analyst's token.
async function call(
  path: string,
  options: { method?: string; token?: string; body?: unknown } = {},
): Promise<Response | null> {
  // without a key every request would fail, so say so once and clearly.
  if (!API_KEY) {
    console.error("ENGINE_API_KEY is not set");
    return null;
  }
  try {
    // the key and the token go in headers, the browser never sees them.
    return await fetch(BASE + path, {
      method: options.method ?? "GET",
      // answers are never reused, a verdict must show at once.
      cache: "no-store",
      headers: {
        "x-api-key": API_KEY,
        "content-type": "application/json",
        ...(options.token ? { authorization: `Bearer ${options.token}` } : {}),
      },
      body:
        options.body === undefined ? undefined : JSON.stringify(options.body),
      // a slow engine must not hang the page.
      signal: AbortSignal.timeout(TIMEOUT_MS),
    });
  } catch {
    // the engine is not reachable.
    return null;
  }
}

// checks a username and password.
export async function login(
  username: string,
  password: string,
): Promise<LoginResult> {
  // ask the engine.
  const response = await call("/v1/auth/login", {
    method: "POST",
    body: { username, password },
  });
  // no answer at all.
  if (!response) return { kind: "down" };
  // a wrong username or password.
  if (response.status === 401) return { kind: "bad" };
  // too many logins at once.
  if (response.status === 503) return { kind: "busy" };
  // anything else that is not a success.
  if (!response.ok) return { kind: "down" };
  // the token and how long it lasts.
  const data = (await response.json()) as { token: string; expires_in: number };
  // done.
  return { kind: "ok", token: data.token, maxAge: data.expires_in };
}

// finds who is logged in, nothing comes back when the session is not valid.
export async function me(
  token: string,
): Promise<{ username: string; role: Role } | null> {
  // ask the engine.
  const response = await call("/v1/auth/me", { token });
  // a bad session or a down engine both count as not logged in.
  if (!response || !response.ok) return null;
  // the name and the role.
  return (await response.json()) as { username: string; role: Role };
}

// reads one page of open cases, nothing comes back when the session is not valid.
export async function listCases(
  token: string,
  after: number,
): Promise<CaseRow[] | null> {
  // ask the engine, the page size is fixed.
  const response = await call(`/v1/cases?limit=50&after=${after}`, { token });
  // a bad session or a down engine.
  if (!response || !response.ok) return null;
  // the cases.
  return (await response.json()) as CaseRow[];
}

// sends an analyst's verdict.
export async function sendVerdict(
  token: string,
  caseId: number,
  verdict: "fraud" | "false_alarm" | "unblock",
  note: string | undefined,
): Promise<VerdictResult> {
  // ask the engine.
  const response = await call(`/v1/cases/${caseId}/verdict`, {
    method: "POST",
    token,
    body: { verdict, note },
  });
  // no answer.
  if (!response) return "down";
  // accepted.
  if (response.ok) return "ok";
  // the session ended.
  if (response.status === 401) return "login";
  // a viewer tried to give a verdict.
  if (response.status === 403) return "forbidden";
  // the case is gone or already has a verdict.
  if (response.status === 404) return "closed";
  // the engine refused the note.
  if (response.status === 422) return "invalid";
  // anything else.
  return "down";
}

// ends the session in the engine, a failure does not matter because the cookie is removed anyway.
export async function logout(token: string): Promise<void> {
  // ask the engine.
  await call("/v1/auth/logout", { method: "POST", token });
}
