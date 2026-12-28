/**
 * `bun run pack [-- --out DIR] [--sign-key FILE] [--variant bundle|source|both]`: this app's
 * installation packages (`.spaceapp`, ai-space docs/app-packages.md) for the machine that runs it.
 *
 * The server is a native binary, so a package names one platform (`darwin/arm64`, `linux/x64`, ...):
 * ai-space's `space app release` packs `any/any` only, which refuses native executables. This script
 * does what release does, with a concrete target: it copies the source entries of space.release.yaml's
 * build: section to a scratch directory, runs the build there (scripts/build.sh: Cargo, the wasm32
 * target, wasm-bindgen-cli), and packs with `space app pack --target <this machine>`:
 * `whiteboard-<version>-<os>-<arch>.spaceapp` (bin/, dist/, icon.svg) and the `-source` variant.
 * The checkout is never written to. Another platform's package is built on that platform.
 *
 * The CLI is SPACE_CLI (the `space` binary or ai-space's src/index.ts), else `space` on PATH, else
 * the Local edition's installed release.
 */
import { mkdtemp, rm } from "node:fs/promises";
import { homedir, tmpdir } from "node:os";
import { join, resolve } from "node:path";

type Build = { install?: string | string[]; run: string | string[]; include: string[]; source: string[] };

const root = resolve(import.meta.dir, "..");
const args = Bun.argv.slice(2);
const flag = (name: string) => { const i = args.indexOf(name); return i >= 0 ? args[i + 1] : undefined; };
const outDir = resolve(flag("--out") ?? join(tmpdir(), "space-packages"));
const signKey = flag("--sign-key");
const variant = flag("--variant") ?? "both";
if (!["bundle", "source", "both"].includes(variant)) throw new Error("--variant is bundle, source or both");

const os = { darwin: "darwin", linux: "linux" }[process.platform as string];
const arch = { arm64: "arm64", x64: "x64" }[process.arch as string];
if (!os || !arch) throw new Error(`no package target for ${process.platform}/${process.arch}: ai-space targets are linux or darwin on x64 or arm64`);

const manifest = Bun.YAML.parse(await Bun.file(join(root, "space.release.yaml")).text()) as { name: string; version: string; build: Build };
const { name, version, build } = manifest;
const list = (v: string | string[] | undefined) => (v === undefined ? [] : typeof v === "string" ? [v] : v);

const work = await mkdtemp(join(tmpdir(), `${name}-pack-`));
try {
  // The source entries (and space.yaml, which `space app pack` reads first and the release manifest replaces).
  const entries = [...new Set(["space.yaml", ...build.source, ...build.include.filter((p) => !["bin", "dist"].includes(p))])];
  for (const entry of entries) await Bun.$`cp -R ${join(root, entry)} ${join(work, entry)}`;
  for (const command of [...list(build.install), ...list(build.run)]) {
    console.log(`$ ${command}`);
    await Bun.$`sh -c ${command}`.cwd(work);
  }
  await Bun.$`mkdir -p ${outDir}`;
  const cli = await spaceCli();
  const pack = async (kind: "bundle" | "source") => {
    const include = kind === "bundle" ? build.include : [...new Set([...build.include, ...build.source])];
    const output = join(outDir, `${name}-${version}-${os}-${arch}${kind === "source" ? "-source" : ""}.spaceapp`);
    const cmd = [...cli, "app", "pack", work, "--output", output, "--include", include.join(","), "--manifest", join(work, "space.release.yaml"),
      "--target", `${os}/${arch}`, ...(kind === "source" ? ["--source-included"] : []), ...(signKey ? ["--sign-key", resolve(signKey)] : [])];
    const proc = Bun.spawn(cmd, { stdin: "ignore", stdout: "inherit", stderr: "inherit" });
    if (await proc.exited) throw new Error(`space app pack (${kind}) failed`);
  };
  if (variant !== "source") await pack("bundle");
  if (variant !== "bundle") await pack("source");
} finally {
  await rm(work, { recursive: true, force: true });
}

async function spaceCli(): Promise<string[]> {
  const asCommand = (path: string) => (path.endsWith(".ts") ? [process.execPath, path] : [path]);
  if (process.env.SPACE_CLI) return asCommand(process.env.SPACE_CLI);
  const onPath = Bun.which("space");
  if (onPath) return [onPath];
  for (const release of [join(homedir(), "Library/Application Support/ai-space/local/current"), join(homedir(), ".local/share/ai-space/local/current")]) {
    const index = join(release, "src/index.ts");
    if (await Bun.file(index).exists()) return asCommand(index);
  }
  throw new Error("ai-space's CLI was not found: set SPACE_CLI to the `space` binary or to ai-space's src/index.ts");
}
