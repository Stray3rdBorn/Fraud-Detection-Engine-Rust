// moves a visitor to another page.
import { redirect } from "next/navigation";

// the start page has nothing to show, the case list decides whether a login is needed.
export default function Home() {
  // go to the case list.
  redirect("/cases");
}
