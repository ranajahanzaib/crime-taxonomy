import type { NextConfig } from "next";

const nextConfig: NextConfig = {
  output: "export",
  allowedDevOrigins: ["127.0.0.1"],
  // Export each route as a directory index so Cloudflare Pages can serve
  // clean URLs such as /explore/ and /classification/0110/.
  trailingSlash: true,
};
export default nextConfig;
