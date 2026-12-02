import type { NextConfig } from "next";

// settings of the analyst page.
const config: NextConfig = {
  devIndicators: false,
  // the header that names the framework is not needed.
  poweredByHeader: false,
  // headers added to every page, they stop the page from being framed, from guessing file types and from leaking the address.
  async headers() {
    return [
      {
        source: "/(.*)",
        headers: [
          { key: "X-Frame-Options", value: "DENY" },
          { key: "X-Content-Type-Options", value: "nosniff" },
          { key: "Referrer-Policy", value: "no-referrer" },
          // forms may only send to this site, the page may not be framed and no other base address may be set.
          {
            key: "Content-Security-Policy",
            value:
              "frame-ancestors 'none'; base-uri 'self'; form-action 'self'",
          },
        ],
      },
    ];
  },
};

export default config;
