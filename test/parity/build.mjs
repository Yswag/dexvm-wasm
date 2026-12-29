// Rebuilds parity.dex and expected.txt: compiles src/ once, runs it on a JVM
// with the real libraries, and converts the same classes to dex.
//
//   node test/parity/build.mjs      (needs a JDK 17+ on PATH)
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { listen, site } from './server.mjs';
import { toolchain } from './toolchain.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const { compiler, libraries, plugin, r8 } = await toolchain();
const out = fs.mkdtempSync(path.join(os.tmpdir(), 'parity-'));
const run = (command, args) => execFileSync(command, args, { stdio: ['ignore', 'inherit', 'inherit'] });
const list = (dir) => fs.readdirSync(path.join(HERE, dir)).map((f) => path.join(HERE, dir, f));

try {
  const stubs = path.join(out, 'stubs');
  const classes = path.join(out, 'classes');
  const classpath = [...libraries, stubs].join(path.delimiter);
  run('javac', ['--release', '17', '-nowarn', '-cp', classpath, '-d', stubs, ...list('stubs')]);
  run('java', [
    '-cp', compiler.join(path.delimiter), 'org.jetbrains.kotlin.cli.jvm.K2JVMCompiler',
    '-no-stdlib', '-no-reflect', '-nowarn', '-jvm-target', '17',
    // R8 removes these from released extensions.
    '-Xno-param-assertions', '-Xno-call-assertions', '-Xno-receiver-assertions', `-Xplugin=${plugin}`,
    '-cp', classpath, '-d', classes, ...list('src'),
  ]);

  const server = await listen(site());
  const base = `http://127.0.0.1:${server.address().port}`;
  const java = spawn('java', [
    '-Duser.language=en', '-Duser.country=US', '-Duser.timezone=UTC', '-Dfile.encoding=UTF-8', '-Dstdout.encoding=UTF-8',
    '-cp', [classes, ...libraries, stubs].join(path.delimiter), 'parity.EntryKt', base,
  ], { stdio: ['ignore', 'pipe', 'inherit'] });
  const chunks = [];
  for await (const chunk of java.stdout) chunks.push(chunk);
  if (java.exitCode ?? (await new Promise((resolve) => java.on('exit', resolve)))) throw new Error('the JVM run failed');
  server.close();
  const lines = Buffer.concat(chunks).toString().split(/\r?\n/).filter((line) => line && line.split('\t')[2] !== '?');
  fs.writeFileSync(path.join(HERE, 'expected.txt'), `${lines.join('\n')}\n`);

  const files = fs.readdirSync(classes, { recursive: true }).filter((f) => f.endsWith('.class')).map((f) => path.join(classes, f));
  const args = path.join(out, 'd8.txt');
  fs.writeFileSync(args, files.join('\n'));
  const libs = [...libraries, stubs].flatMap((l) => ['--classpath', l]);
  run('java', ['-cp', r8, 'com.android.tools.r8.D8', '--release', '--min-api', '26', '--lib', process.env.JAVA_HOME || javaHome(), ...libs, '--output', out, `@${args}`]);
  fs.copyFileSync(path.join(out, 'classes.dex'), path.join(HERE, 'parity.dex'));
  console.log(`${lines.length} checks, ${files.length} classes`);
} finally {
  fs.rmSync(out, { recursive: true, force: true });
}

function javaHome() {
  const text = execFileSync('java', ['-XshowSettings:properties', '-version'], { stdio: ['ignore', 'pipe', 'pipe'] });
  return text.toString().match(/java\.home = (.*)/)?.[1].trim();
}
