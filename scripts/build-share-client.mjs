import { build } from "esbuild";
import { basename, dirname, resolve } from "node:path";

const outfile = process.argv[2];
if (!outfile) throw new Error("Usage: npm run build:share-client -- <output-file>");

await build({
  entryPoints: [
    {
      in: resolve("packages/website/src/collaborative-agent-share.ts"),
      out: basename(outfile, ".js"),
    },
    {
      in: resolve("packages/website/src/shared-session-questions.ts"),
      out: "paseo-share-questions",
    },
  ],
  outdir: dirname(resolve(outfile)),
  bundle: true,
  format: "esm",
  platform: "browser",
  target: "es2022",
  minify: true,
  logLevel: "info",
});
