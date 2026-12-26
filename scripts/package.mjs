import assert from "node:assert/strict";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { getMcpConfigForManifest, packExtension, unpackExtension } from "@anthropic-ai/mcpb";
import Ajv2020 from "ajv/dist/2020.js";
import { buildBinary, packageMetadata, repo, run, smoke, stageBinary } from "./package-common.mjs";
import { thirdPartyNotices } from "./third-party-notices.mjs";

assert.equal(process.platform, "darwin", "Desktop packaging currently supports macOS only");
const cpu = { arm64: "aarch64", x64: "x86_64" }[process.arch];
assert(cpu, `Unsupported macOS architecture: ${process.arch}`);
const target = `${cpu}-apple-darwin`;
const pkg = packageMetadata();
const { name, version, description } = pkg;
const label = `${name}-${version}-macos-${process.arch}`;
const author = { name: "Wanderlog MCP contributors" };
const entryPoint = `server/${name}`;
const args = ["serve"];

function json(path, value) {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, `${JSON.stringify(value, null, 2)}\n`);
}

function readJson(path) {
  return JSON.parse(readFileSync(path, "utf8"));
}

async function validatePortable(document) {
  const response = await fetch(document.$schema, { signal: AbortSignal.timeout(15_000) });
  assert(response.ok, `Cannot fetch schema: ${document.$schema}`);
  const validator = new Ajv2020({ strict: false }).compile(await response.json());
  assert(validator(document), JSON.stringify(validator.errors));
}

console.log(`Building ${label}...`);
const binary = buildBinary(pkg, target);
assert.equal(run("/usr/bin/lipo", ["-archs", binary]), process.arch === "x64" ? "x86_64" : "arm64");
const expectedTools = await smoke(binary, args, repo, pkg);
const notices = thirdPartyNotices(repo, target, name);
console.log(`Third-party notices: ${notices.count} crates`);
const output = mkdtempSync(join(tmpdir(), `${name}-packages-`));
const staging = mkdtempSync(join(tmpdir(), `${name}-staging-`));

try {
  const claude = join(staging, "claude");
  stageBinary(claude, entryPoint, binary, notices);
  const manifest = {
    manifest_version: "0.3", name, version, description, author,
    display_name: `Wanderlog (macOS ${process.arch})`,
    server: {
      type: "binary", entry_point: entryPoint,
      mcp_config: {
        command: `\${__dirname}/${entryPoint}`, args,
        env: { WANDERLOG_COOKIE: "${user_config.cookie}" },
      },
    },
    compatibility: { platforms: ["darwin"] },
    privacy_policies: ["https://github.com/cebrusfs/wanderlog-mcp-rs/blob/main/PRIVACY.md"],
    tools: expectedTools.map(({ name, description }) => ({ name, description })),
    user_config: {
      cookie: {
        type: "string", title: "Wanderlog session cookie (optional)",
        description: "Leave blank to use your existing macOS Keychain session. A supplied cookie overrides it for this extension only.",
        required: false, default: "", sensitive: true,
      },
    },
  };
  json(join(claude, "manifest.json"), manifest);
  const mcpb = join(output, `${label}.mcpb`);
  assert(await packExtension({ extensionPath: claude, outputPath: mcpb, silent: true }), "MCPB packing failed");

  const marketplace = join(output, `${label}-openai`);
  const plugin = join(marketplace, "plugins", name);
  stageBinary(plugin, entryPoint, binary, notices);
  const schemaRoot = "https://agent-plugins.org/schemas/1.0.0";
  const pluginManifest = {
    $schema: `${schemaRoot}/plugin.schema.json`, name, version, description, author,
    extensions: { "com.openai": { interface: {
      displayName: `Wanderlog (macOS ${process.arch})`,
      shortDescription: "Read and edit your Wanderlog trips", category: "Productivity",
    } } },
  };
  const mcp = {
    $schema: `${schemaRoot}/mcp.schema.json`,
    mcpServers: { wanderlog: { type: "stdio", command: `./${entryPoint}`, args } },
  };
  await Promise.all([validatePortable(pluginManifest), validatePortable(mcp)]);
  json(join(plugin, "plugin.json"), pluginManifest);
  json(join(plugin, "mcp.json"), mcp);
  json(join(marketplace, ".agents/plugins/marketplace.json"), {
    name: "wanderlog-local", interface: { displayName: "Wanderlog local" },
    plugins: [{ name, source: { source: "local", path: `./plugins/${name}` },
      policy: { installation: "AVAILABLE", authentication: "ON_INSTALL" }, category: "Productivity" }],
  });
  for (const path of ["README.md", "LICENSE", "NOTICE", "PRIVACY.md", "docs/tools.md", "docs/development.md",
    "docs/desktop.md", "docs/linux.md", "docs/protocol.md", "sites/chatgpt/INSTALL.md"]) {
    mkdirSync(dirname(join(marketplace, path)), { recursive: true });
    copyFileSync(join(repo, path), join(marketplace, path));
  }
  const zip = `${marketplace}.zip`;
  run("/usr/bin/ditto", ["-c", "-k", "--keepParent", "--norsrc", marketplace, zip]);

  // Re-extract into paths containing spaces, as real client caches often do.
  const claudeExtracted = join(staging, "Claude installed");
  assert(await unpackExtension({ mcpbPath: mcpb, outputDir: claudeExtracted, silent: true }));
  const installedManifest = readJson(join(claudeExtracted, "manifest.json"));
  const configOptions = { manifest: installedManifest, extensionPath: claudeExtracted, systemDirs: {}, pathSeparator: "/" };
  const config = await getMcpConfigForManifest({ ...configOptions, userConfig: {} });
  assert(config, "Optional cookie must not block startup");
  assert.equal(config.env.WANDERLOG_COOKIE, "");
  const supplied = await getMcpConfigForManifest({ ...configOptions, userConfig: { cookie: "test-cookie" } });
  assert.equal(supplied.env.WANDERLOG_COOKIE, "test-cookie");
  assert.deepEqual(await smoke(config.command, config.args, claudeExtracted, installedManifest), expectedTools);

  const openaiExtracted = join(staging, "OpenAI installed");
  run("/usr/bin/ditto", ["-x", "-k", zip, openaiExtracted]);
  const installedRoot = join(openaiExtracted, `${label}-openai`);
  const catalog = readJson(join(installedRoot, ".agents/plugins/marketplace.json"));
  const installedPlugin = resolve(installedRoot, catalog.plugins[0].source.path);
  const installedMcp = readJson(join(installedPlugin, "mcp.json")).mcpServers.wanderlog;
  assert(installedMcp.command.startsWith("./"), "Bundled commands must be plugin-relative");
  assert.deepEqual(await smoke(resolve(installedPlugin, installedMcp.command), installedMcp.args, installedPlugin,
    readJson(join(installedPlugin, "plugin.json"))), expectedTools);
  for (const installed of [join(claudeExtracted, entryPoint), join(installedPlugin, entryPoint)]) {
    assert(readFileSync(binary).equals(readFileSync(installed)), "Archive changed the binary");
  }
  console.log(`Verified both extracted packages: ${expectedTools.length} MCP tools, optional cookie, executable permissions, relocation, matching binaries.`);
  console.log(`Artifacts: ${output}`);
} finally {
  rmSync(staging, { recursive: true, force: true });
}
