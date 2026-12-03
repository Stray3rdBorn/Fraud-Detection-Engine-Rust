"use server";

// tells the page to fetch fresh data.
import { revalidatePath } from "next/cache";
// moves the visitor to another page.
import { redirect } from "next/navigation";
// the engine calls.
import { logout, sendVerdict } from "@/lib/engine";
// reads and removes the session cookie.
import { clearToken, getToken } from "@/lib/session";

// runs when a Fraud, False alarm or Unblock button is pressed, on the server only.
export async function verdictAction(formData: FormData): Promise<void> {
  // no cookie means no login.
  const token = await getToken();
  // back to the login page.
  if (!token) redirect("/login?error=expired");
  // the fields of the form.
  const caseId = Number(formData.get("case_id"));
  // which button was pressed.
  const verdict = formData.get("verdict");
  // the optional note.
  const rawNote = formData.get("note");
  // the page the analyst was on, so the list stays where it was.
  const after = Number(formData.get("after") ?? 0);
  // only a real case number and one of the three verdicts go on.
  if (
    !Number.isSafeInteger(caseId) ||
    caseId <= 0 ||
    (verdict !== "fraud" && verdict !== "false_alarm" && verdict !== "unblock")
  ) {
    // nothing is sent to the engine.
    redirect("/cases?notice=invalid");
  }
  // an empty note is no note.
  const note =
    typeof rawNote === "string" && rawNote.trim()
      ? rawNote.trim().slice(0, 500)
      : undefined;
  // ask the engine, it checks the session and the role again.
  const result = await sendVerdict(token, caseId, verdict, note);
  // a session that ended goes back to the login page.
  if (result === "login") redirect("/login?error=expired");
  // the case list must be read again.
  revalidatePath("/cases");
  // come back to the same page of the list.
  const back =
    Number.isSafeInteger(after) && after > 0
      ? `/cases?after=${after}`
      : "/cases";
  // a good verdict shows the list, anything else adds a notice.
  redirect(
    result === "ok"
      ? back
      : `${back}${back.includes("?") ? "&" : "?"}notice=${result}`,
  );
}

// runs when the Log out button is pressed.
export async function logoutAction(): Promise<void> {
  // the token, if there is one.
  const token = await getToken();
  // end the session in the engine, so the token stops working everywhere.
  if (token) await logout(token);
  // remove the cookie.
  await clearToken();
  // back to the login page.
  redirect("/login");
}
