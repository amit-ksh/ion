#!/usr/bin/env bun
//
// Build and package the Windows release: a portable zip and the Inno Setup
// installer the in-app updater re-runs silently. Mirrors bundle-linux.sh for
// the archive half and resources/windows/ion.iss for the installer half.
//
// Usage:
//   bun scripts/bundle-windows.ts
//
// Env:
//   CARGO_TARGET_DIR              cargo target directory (default: target)
//   WINDOWS_CERTIFICATE           base64 Authenticode .pfx (optional)
//   WINDOWS_CERTIFICATE_PASSWORD  password for it
//   ION_TEST_INSTALLER            leave out the experimental computer-use helper
//                                 and the Linux sandbox worker, for a PC that
//                                 cannot build them. Never for a release
//   ION_EDITION                   one word; packs a second app with its own name
//                                 and data that sits beside the normal one
//   NEMO_SPEECH_PREFIX          verified NeMo-Speech.cpp CPU install prefix
import { $ } from "bun";
import { bundleComputerUse, tar } from "./cua-driver";
import { bundleSandboxWorker } from "./sandbox-worker";
import { existsSync, readdirSync, statSync } from "node:fs";
import { copyFile, cp, mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, join, resolve } from "node:path";

const packageName = "ion";
const projectRoot = resolve(import.meta.dir, "..");

/** The updater picks its feed by Rust arch name, so the installer carries
 *  that rather than the full triple. */
const architectureForTarget: Record<string, string> = {
  "x86_64-pc-windows-msvc": "x86_64",
  "aarch64-pc-windows-msvc": "aarch64",
};

interface CargoMetadata {
  packages: { name: string; version: string }[];
}

/** Inno Setup's compiler, however it was installed. */
function findInnoSetupCompiler(): string {
  const onPath = Bun.which("ISCC.exe") ?? Bun.which("iscc");
  if (onPath) return onPath;
  for (const base of [
    process.env.ProgramFiles,
    process.env["ProgramFiles(x86)"],
  ]) {
    if (!base) continue;
    const candidate = join(base, "Inno Setup 6", "ISCC.exe");
    if (existsSync(candidate)) return candidate;
  }
  throw new Error(
    "ISCC.exe was not found. Install Inno Setup 6 (choco install innosetup).",
  );
}

/** The newest signtool in the installed Windows SDKs, preferring the host's
 *  own architecture. An SDK lays these out as `bin\<version>\<arch>`, with
 *  older ones dropping the version directory. */
function findSigntool(): string {
  const root = join(
    process.env["ProgramFiles(x86)"] ?? "C:\\Program Files (x86)",
    "Windows Kits",
    "10",
    "bin",
  );
  if (!existsSync(root)) {
    throw new Error(`signtool.exe was not found: ${root} does not exist.`);
  }
  const versionOrder = new Intl.Collator("en", { numeric: true });
  const versions = readdirSync(root).sort((a, b) => versionOrder.compare(b, a));
  // arm64 Windows runs the x64 tool under emulation, so it stays as a
  // fallback rather than a failure.
  const architectures =
    process.arch === "arm64" ? ["arm64", "x64", "x86"] : ["x64", "x86"];
  for (const architecture of architectures) {
    for (const directory of [...versions.map((v) => join(root, v)), root]) {
      const candidate = join(directory, architecture, "signtool.exe");
      if (existsSync(candidate)) return candidate;
    }
  }
  throw new Error(`signtool.exe was not found under ${root}.`);
}

async function sign(
  signtool: string,
  certificate: string,
  password: string,
  files: string[],
): Promise<void> {
  for (const file of files) {
    await $`${signtool} sign /f ${certificate} /p ${password} /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 ${file}`;
  }
}

process.chdir(projectRoot);

if (process.platform !== "win32") {
  throw new Error(
    "bundle-windows.ts builds a native Windows release and must run on Windows.",
  );
}

const targetDirectory = resolve(process.env.CARGO_TARGET_DIR || "target");
const releaseDirectory = join(targetDirectory, "release");
const nemoPrefix = resolve(
  process.env.NEMO_SPEECH_PREFIX ||
    join(process.env.LOCALAPPDATA || "", "Programs", "NeMoSpeech"),
);

async function bundleSpeech(destination: string, architecture: string): Promise<void> {
  const executable = join(nemoPrefix, "bin", "nemo-speech.exe");
  const metadata = join(nemoPrefix, ".nemo-speech-install");
  const licenses = join(nemoPrefix, "share", "licenses", "nemo-speech", "LICENSE");
  const modelIndex = join(nemoPrefix, "share", "nemo-speech", "model-index.json");
  for (const path of [executable, metadata, licenses, modelIndex]) {
    if (!existsSync(path)) throw new Error(`NeMo-Speech.cpp release input is missing: ${path}`);
  }
  const identity = (await Bun.file(metadata).text()).trim();
  if (identity !== `0.1.0 windows ${architecture} cpu`) {
    throw new Error(`Expected NeMo-Speech.cpp 0.1.0 ${architecture} CPU release, found ${identity}`);
  }
  const runtime = join(destination, "nemo-speech");
  await cp(join(nemoPrefix, "bin"), join(runtime, "bin"), { recursive: true });
  await cp(join(nemoPrefix, "share"), join(runtime, "share"), { recursive: true });
  await cp(join(projectRoot, "resources", "speech"), join(runtime, "share", "ion-speech"), { recursive: true });
  const bundled = join(runtime, "bin", "nemo-speech.exe");
  const version = await $`${bundled} --version`.quiet().text();
  if (!version.includes("0.1.0")) throw new Error(`Bundled NeMo-Speech.cpp failed version check: ${version}`);
  console.log(`Bundled NeMo-Speech.cpp ${identity}`);
}

const metadata = JSON.parse(
  await $`cargo metadata --no-deps --format-version 1`.quiet().text(),
) as CargoMetadata;
const version = metadata.packages.find(
  (candidate) => candidate.name === packageName,
)?.version;
if (!version) {
  throw new Error(`Cargo package "${packageName}" was not found.`);
}

const hostLine = (await $`rustc -vV`.quiet().text())
  .split("\n")
  .find((line) => line.startsWith("host: "));
const targetTriple = hostLine?.slice("host: ".length).trim();
const architecture = targetTriple
  ? architectureForTarget[targetTriple]
  : undefined;
if (!targetTriple || !architecture) {
  throw new Error(`Unsupported Windows target ${targetTriple ?? "(unknown)"}`);
}

const edition = process.env.ION_EDITION?.trim();
const fileName = edition ? `ion-${edition}` : "ion";
const packageDirectoryName = `${fileName}-${version}-${targetTriple}`;
const archive = join(releaseDirectory, `${packageDirectoryName}.zip`);
const installer = join(
  releaseDirectory,
  `${fileName}-${version}-${architecture}-Setup.exe`,
);

await $`cargo build --locked --release --package ion --bin ion --bin ion_js_repl --package ion-daemon --bin ion-daemon --package ion-computer-use --bin ion_computer_use`;

const staging = await mkdtemp(join(tmpdir(), "ion-bundle-"));
try {
  // Both executables stay side by side: the app resolves the daemon next to
  // itself, so the layout is what makes an extracted zip runnable in place.
  const packageDirectory = join(staging, packageDirectoryName);
  await mkdir(packageDirectory, { recursive: true });
  const complete = !process.env.ION_TEST_INSTALLER;
  if (complete) {
    await bundleComputerUse(
      packageDirectory,
      join(packageDirectory, "resources"),
      "release",
    );
  } else {
    console.log("Test installer: no computer-use helper and no sandbox worker.");
  }
  for (const name of ["ion.exe", "ion-daemon.exe"]) {
    await copyFile(join(releaseDirectory, name), join(packageDirectory, name));
  }
  await bundleSpeech(packageDirectory, architecture);
  // Uploaded into the user's own Token Factory project to build its sandbox
  // image. A Linux executable, so it is not Authenticode-signed.
  if (complete) await bundleSandboxWorker(packageDirectory);
  await copyFile(
    join(projectRoot, "LICENSE"),
    join(packageDirectory, "LICENSE"),
  );

  // Authenticode has to be applied before anything is packaged, so the
  // executables inside the zip and the installer are all signed. Unsigned
  // builds still package, so a fork without a certificate can release.
  const certificateData = process.env.WINDOWS_CERTIFICATE;
  const certificatePassword = process.env.WINDOWS_CERTIFICATE_PASSWORD;
  let certificate: string | undefined;
  let signtool: string | undefined;
  if (certificateData && certificatePassword) {
    certificate = join(staging, "certificate.pfx");
    await writeFile(certificate, Buffer.from(certificateData, "base64"));
    signtool = findSigntool();
    await sign(signtool, certificate, certificatePassword, [
      join(packageDirectory, "ion.exe"),
      join(packageDirectory, "ion-daemon.exe"),
      ...(complete
        ? ["ion_js_repl.exe", "ion_computer_use.exe", "cua_driver_sdk.dll", "cua-driver-uia.exe"]
        : []
      ).map((name) => join(packageDirectory, name)),
    ]);
  } else {
    console.log("No WINDOWS_CERTIFICATE set; packaging unsigned binaries.");
  }

  await mkdir(releaseDirectory, { recursive: true });
  await rm(archive, { force: true });
  // Windows 10 1803 and later ship bsdtar, which writes a zip when the output
  // name says so — no PowerShell, and the same one-versioned-directory layout
  // the Linux tarball uses.
  await $`${tar} -a -c -f ${archive} -C ${staging} ${packageDirectoryName}`;
  console.log(`Created ${archive}`);

  // The same signed daemon alone, for Windows PCs that Ion reaches over SSH.
  // Windows on Arm runs the x86_64 one, so only that is published.
  if (architecture === "x86_64" && !edition) {
    const daemon = join(
      releaseDirectory,
      "ion-daemon-x86_64-pc-windows-msvc.tar.gz",
    );
    await $`${tar} -c -z -f ${daemon} -C ${packageDirectory} ion-daemon.exe`;
    const hash = new Bun.CryptoHasher("sha256")
      .update(await Bun.file(daemon).arrayBuffer())
      .digest("hex");
    await writeFile(`${daemon}.sha256`, `${hash}  ${basename(daemon)}\n`);
    console.log(`Created ${daemon}`);
  }

  // The installer is what the in-app updater downloads and re-runs, so it
  // ships from the same signed staging directory as the zip.
  await rm(installer, { force: true });
  await $`${findInnoSetupCompiler()} ${edition ? [`/DEdition=${edition}`] : []} ${`/DAppVersion=${version}`} ${`/DArch=${architecture}`} ${`/DStageDir=${packageDirectory}`} ${`/DOutputDir=${releaseDirectory}`} ${join(projectRoot, "resources", "windows", "ion.iss")}`;
  if (!existsSync(installer)) {
    throw new Error(`ISCC did not produce ${installer}`);
  }
  if (certificate && signtool && certificatePassword) {
    await sign(signtool, certificate, certificatePassword, [installer]);
  }
  console.log(`Created ${installer} (${statSync(installer).size} bytes)`);
} finally {
  await rm(staging, { recursive: true, force: true });
}
