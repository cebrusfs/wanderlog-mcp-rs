import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { constants, accessSync, chmodSync, copyFileSync, mkdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";

export const repo = resolve(dirname(fileURLToPath(import.meta.url)), "..");

export function run(command, args, options = {}) {
  const result = spawnSync(command, args, { cwd: repo, encoding: "utf8", timeout: 120_000, ...options });
  if (result.error) throw result.error;
  assert.equal(result.status, 0, `${command} failed: ${result.stderr ?? ""}`);
  return result.stdout?.trim();
}

export function packageMetadata() {
  const metadata = JSON.parse(run("cargo", ["metadata", "--no-deps", "--format-version", "1", "--locked"]));
  const { name, version, description } = metadata.packages.find((pkg) => pkg.name === "wanderlog-mcp");
  return { name, version, description, targetDirectory: metadata.target_directory };
}

// Rust embeds panic locations from dependencies even in stripped release builds.
// Encoded flags keep build paths containing spaces intact. The last matching prefix wins.
export function releaseEnv(targetDirectory) {
  const env = process.env;
  const flags = env.CARGO_ENCODED_RUSTFLAGS?.split("\x1f") ?? env.RUSTFLAGS?.split(/\s+/) ?? [];
  const paths = [
    [homedir(), "/home/build"],
    [resolve(env.CARGO_HOME || join(homedir(), ".cargo")), "/cargo"],
    [repo, "/src"],
    [targetDirectory, "/target"],
  ];
  for (const [from, to] of paths) flags.push(`--remap-path-prefix=${from}=${to}`);
  return { ...env, CARGO_ENCODED_RUSTFLAGS: flags.filter(Boolean).join("\x1f") };
}

export function buildBinary({ name, targetDirectory }, target) {
  run("cargo", ["build", "--package", name, "--release", "--locked", "--target", target], {
    stdio: "inherit", timeout: 600_000, env: releaseEnv(targetDirectory),
  });
  return join(targetDirectory, target, "release", name);
}

// Each archive carries the binary and all required license texts.
export function stageBinary(root, entryPoint, binary, notices) {
  const destination = join(root, entryPoint);
  mkdirSync(dirname(destination), { recursive: true });
  copyFileSync(binary, destination);
  chmodSync(destination, 0o755);
  for (const file of ["LICENSE", "NOTICE"]) copyFileSync(join(repo, file), join(root, file));
  const thirdParty = "THIRD_PARTY_NOTICES.txt";
  writeFileSync(join(root, thirdParty), notices.text);
  for (const file of ["LICENSE", "NOTICE", thirdParty]) chmodSync(join(root, file), 0o644);
}

// Only handshake and discovery: no credentials, Keychain access, or Wanderlog requests.
export async function smoke(command, args, cwd, { name, version }) {
  accessSync(command, constants.X_OK);
  const child = spawn(command, args, {
    cwd, env: { PATH: "/usr/bin:/bin" }, stdio: ["pipe", "pipe", "pipe"],
  });
  const lines = createInterface({ input: child.stdout });
  let diagnostics = "";
  child.stderr.on("data", (chunk) => { diagnostics += chunk; });
  try {
    return await new Promise((accept, reject) => {
      const timer = setTimeout(() => reject(new Error(`MCP smoke timed out: ${diagnostics}`)), 10_000);
      const fail = (error) => { clearTimeout(timer); reject(error); };
      child.on("error", fail);
      child.on("exit", (code) => fail(new Error(`MCP exited (${code}): ${diagnostics}`)));
      child.stdin.on("error", fail);
      const send = (value) => child.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", ...value })}\n`);
      lines.on("line", (line) => {
        try {
          const message = JSON.parse(line);
          assert(!message.error, JSON.stringify(message.error));
          if (message.id === 1) {
            assert.equal(message.result.serverInfo.name, name);
            assert.equal(message.result.serverInfo.version, version);
            assert.equal(message.result.protocolVersion, "2025-11-25");
            send({ method: "notifications/initialized" });
            send({ id: 2, method: "tools/list", params: {} });
          } else if (message.id === 2) {
            const tools = message.result.tools;
            assert(tools.length > 0, "No MCP tools discovered");
            assert.equal(new Set(tools.map((tool) => tool.name)).size, tools.length);
            for (const tool of tools) assert.equal(tool.inputSchema.type, "object");
            clearTimeout(timer);
            accept(tools);
          }
        } catch (error) { fail(error); }
      });
      // rmcp's newest protocol omits initialize; this checks desktop-compatible negotiation.
      send({ id: 1, method: "initialize", params: {
        protocolVersion: "2025-11-25", capabilities: {}, clientInfo: { name: "package-smoke", version: "1" },
      } });
    });
  } finally {
    lines.close();
    child.stdin.destroy();
    child.kill("SIGKILL");
  }
}
