"use server";

// moves the visitor to another page.
import { redirect } from "next/navigation";
// the engine call that checks a username and a password.
import { login } from "@/lib/engine";
// stores the session token in the cookie.
import { setToken } from "@/lib/session";

// runs when the login form is sent, on the server only.
export async function loginAction(formData: FormData): Promise<void> {
  // the two fields of the form.
  const username = formData.get("username");
  // the password is never trimmed or changed.
  const password = formData.get("password");
  // only plain text is accepted, a file or a missing field is a wrong login.
  if (typeof username !== "string" || typeof password !== "string") {
    // back to the form.
    redirect("/login?error=bad");
  }
  // ask the engine.
  const result = await login(username.trim(), password);
  // a good login stores the token in the cookie and opens the case list.
  if (result.kind === "ok") {
    // the cookie lasts as long as the session.
    await setToken(result.token, result.maxAge);
    // open the case list.
    redirect("/cases");
  }
  // anything else goes back to the form with the reason.
  redirect(`/login?error=${result.kind}`);
}
