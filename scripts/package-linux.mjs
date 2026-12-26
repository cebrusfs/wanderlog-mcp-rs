import assert from "node:assert/strict";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { buildBinary, packageMetadata, repo, run, smoke, stageBinary } from "./package-common.mjs";
import { thirdPartyNotices } from "./third-party-notices.mjs";

assert(process.platform === "linux" && process.arch === "x64", "Linux packaging requires an x86_64 Linux host");
const target = "x86_64-unknown-linux-gnu";
const pkg = packageMetadata();
const label = `${pkg.name}-${pkg.version}-linux-x86_64`;
console.log(`Building ${label}...`);
const binary = buildBinary(pkg, target);
const notices = thirdPartyNotices(repo, target, pkg.name);
console.log(`Third-party notices: ${notices.count} crates`);

const staging = mkdtempSync(join(tmpdir(), `${pkg.name}-staging-`));
const output = mkdtempSync(join(tmpdir(), `${pkg.name}-linux-packages-`));
try {
  const root = join(staging, "package");
  stageBinary(root, pkg.name, binary, notices);
  copyFileSync(join(repo, "docs/linux.md"), join(root, "INSTALL.md"));
  copyFileSync(join(repo, "PRIVACY.md"), join(root, "PRIVACY.md"));
  const archive = join(output, `${label}.tar.gz`);
  const files = [pkg.name, "INSTALL.md", "PRIVACY.md", "LICENSE", "NOTICE", "THIRD_PARTY_NOTICES.txt"];
  run("tar", ["--owner=0", "--group=0", "-czf", archive, "-C", root, ...files]);

  const extracted = join(staging, "Linux installed");
  mkdirSync(extracted);
  run("tar", ["-xzf", archive, "-C", extracted]);
  for (const file of files) {
    assert(readFileSync(join(root, file)).equals(readFileSync(join(extracted, file))), `Archive changed ${file}`);
  }
  const tools = await smoke(join(extracted, pkg.name), ["serve"], extracted, pkg);
  console.log(`Verified the extracted Linux package: ${tools.length} MCP tools, executable permissions, relocation, matching files.`);
  console.log(`Artifacts: ${output}`);
} catch (error) {
  rmSync(output, { recursive: true, force: true });
  throw error;
} finally {
  rmSync(staging, { recursive: true, force: true });
}
