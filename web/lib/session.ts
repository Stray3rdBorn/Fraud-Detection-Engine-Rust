// this file can only be used on the server.
import "server-only";
// the cookies of the current request.
import { cookies } from "next/headers";

// the name of the cookie that holds the session token.
const NAME = "session";

// reads the session token, nothing comes back when the browser has none.
export async function getToken(): Promise<string | null> {
  // the cookie store of this request.
  const store = await cookies();
  // the value, if any.
  return store.get(NAME)?.value ?? null;
}

// stores the session token in a cookie that scripts cannot read and other sites cannot trigger.
export async function setToken(token: string, maxAge: number): Promise<void> {
  // the cookie store of this request.
  const store = await cookies();
  // httpOnly hides it from scripts, sameSite strict keeps it from being sent with requests started by other sites,
  // secure keeps it off plain HTTP in production.
  store.set(NAME, token, {
    httpOnly: true,
    sameSite: "strict",
    secure: process.env.NODE_ENV === "production",
    path: "/",
    maxAge,
  });
}

// removes the session cookie.
export async function clearToken(): Promise<void> {
  // the cookie store of this request.
  const store = await cookies();
  // delete it.
  store.delete(NAME);
}
