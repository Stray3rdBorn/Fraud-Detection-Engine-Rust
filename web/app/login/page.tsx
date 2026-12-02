// moves the visitor to another page.
import { redirect } from "next/navigation";
// the engine call that tells who is logged in.
import { me } from "@/lib/engine";
// reads the session cookie.
import { getToken } from "@/lib/session";
// the function that handles the form.
import { loginAction } from "./actions";

// the texts for the reasons a login page can be shown again, only these exact keys are used.
const MESSAGES: Record<string, string> = {
  bad: "Wrong username or password!",
  busy: "Too many logins right now, try again in a moment.",
  down: "The engine is not reachable.",
  expired: "Your session ended, log in again.",
};

// the login page.
export default async function LoginPage({
  searchParams,
}: {
  searchParams: Promise<{ error?: string }>;
}) {
  // someone who is already logged in goes straight to the cases.
  const token = await getToken();
  // a stale cookie does not count.
  if (token && (await me(token))) redirect("/cases");
  // the reason from the address, if any.
  const { error } = await searchParams;
  // only known keys give a message, anything else in the address is ignored.
  const message =
    error && Object.hasOwn(MESSAGES, error) ? MESSAGES[error] : null;
  // the form sends to the server function, no script is needed in the browser.
  return (
    <main className="login">
      <div className="login-card">
        <h1>Fraud Analyst Login</h1>
        {message && <p className="notice">{message}</p>}
        <form action={loginAction}>
          <input
            type="text"
            name="username"
            placeholder="Username"
            autoComplete="username"
            required
            maxLength={32}
          />
          <input
            type="password"
            name="password"
            placeholder="Password"
            autoComplete="current-password"
            required
            maxLength={128}
          />
          <button type="submit" style={{ background: "#198019" }}>
            Log in
          </button>
        </form>
      </div>
    </main>
  );
}
