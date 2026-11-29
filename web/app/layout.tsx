// the type of the page parts that are passed in.
import type { ReactNode } from "react";
// the styles of the whole app.
import "./globals.css";

// the title shown in the browser tab.
export const metadata = { title: "Fraud analyst page" };

// the frame around every page.
export default function RootLayout({ children }: { children: ReactNode }) {
  // a plain page, the content of each route goes into the body.
  return (
    <html lang="en">
      <body>{children}</body>
    </html>
  );
}
