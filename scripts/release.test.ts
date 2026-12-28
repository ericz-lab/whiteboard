import { expect, test } from "bun:test";
import { readdir } from "node:fs/promises";
import { join } from "node:path";

// The package's declaration (space.release.yaml, spec 2) and the git deployment's (space.yaml,
// spec 1) describe the same app until the deployment moves to the package: they must not drift.

const root = join(import.meta.dir, "..");
const read = async (file: string) => Bun.YAML.parse(await Bun.file(join(root, file)).text()) as Record<string, unknown>;

test("space.release.yaml carries space.yaml's components", async () => {
  const source = await read("space.yaml");
  const release = await read("space.release.yaml");
  const { spec: _s, service, url: _u, deploy: _d, ...components } = source;
  const { spec, version, requires, offline, launch, build, ...releaseComponents } = release;
  expect(releaseComponents).toEqual(components);
  expect(spec).toBe(2);
  // One version for the crates, the release tooling and the package.
  const cargo = Bun.TOML.parse(await Bun.file(join(root, "Cargo.toml")).text()) as { workspace: { package: { version: string } } };
  expect(version).toBe(cargo.workspace.package.version);
  expect(version).toBe((await Bun.file(join(root, "package.json")).json()).version);
  expect(requires).toEqual({ spaceApi: 1 });
  expect(offline).toBeDefined();
  const svc = service as { command: string; health: string; env?: unknown };
  expect(launch).toMatchObject({ kind: "process", runtime: "native", entry: svc.command, health: svc.health });
  expect(build).toMatchObject({ run: "scripts/build.sh" });
  // The server finds the page in dist/ beside it; the manifest icon is icon.svg.
  expect((build as { include: string[] }).include).toEqual(expect.arrayContaining(["bin", "dist", "icon.svg"]));
  // A package gets no service.env: a value added there must become a code default first.
  expect(svc.env).toBeUndefined();
});

// A Space before ai-space PR 190 validates a package by writing its components out with Bun.YAML.stringify
// and reading them back; Bun 1.3.0 cannot read " ... " in a quoted string, so such a package fails to install there.
test("space.release.yaml survives Bun's YAML round trip", async () => {
  const release = await read("space.release.yaml");
  expect(Bun.YAML.parse(Bun.YAML.stringify(release))).toEqual(release);
});

// The package with source carries the checkout without the git deployment's host hook (deploy/).
// A new top-level file must be placed on one side.
test("the source package leaves deploy/ out and names everything else", async () => {
  const build = (await read("space.release.yaml")).build as { include: string[]; source: string[] };
  const left = ["deploy"];
  // Never packed (secrets, local data, build output, git) and space.yaml, which is always packed.
  const never = [".git", ".github", "node_modules", ".env", ".DS_Store", "data", "dist", "dist.new", "dist.old", "bin", "target", "AGENTS.local.md", "space.yaml"];
  const entries = (await readdir(root)).filter((n) => !never.includes(n) && !left.includes(n)).sort();
  expect([...new Set([...build.include, ...build.source])].filter((n) => n !== "dist" && n !== "bin").sort()).toEqual(entries);
  for (const name of left) expect(build.source).not.toContain(name);
});
