// Downloads the compiler, D8 and the real libraries (the versions keiyoushi
// builds against) into a cache directory, and returns their paths.
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const CENTRAL = 'https://repo1.maven.org/maven2';
const GOOGLE = 'https://dl.google.com/dl/android/maven2';
const KOTLIN = '2.4.10';

const COMPILER = [
  `org.jetbrains.kotlin:kotlin-compiler-embeddable:${KOTLIN}`,
  `org.jetbrains.kotlin:kotlin-stdlib:${KOTLIN}`,
  `org.jetbrains.kotlin:kotlin-script-runtime:${KOTLIN}`,
  `org.jetbrains.kotlin:kotlin-reflect:1.6.10`,
  `org.jetbrains.kotlin:kotlin-daemon-embeddable:${KOTLIN}`,
  'org.jetbrains.kotlinx:kotlinx-coroutines-core-jvm:1.11.0',
  'org.jetbrains:annotations:13.0',
];
const SERIALIZATION_PLUGIN = `org.jetbrains.kotlin:kotlin-serialization-compiler-plugin-embeddable:${KOTLIN}`;
const LIBRARIES = [
  `org.jetbrains.kotlin:kotlin-stdlib:${KOTLIN}`,
  'org.jetbrains.kotlinx:kotlinx-coroutines-core-jvm:1.11.0',
  'org.jetbrains.kotlinx:kotlinx-serialization-core-jvm:1.11.0',
  'org.jetbrains.kotlinx:kotlinx-serialization-json-jvm:1.11.0',
  'com.squareup.okhttp3:okhttp-jvm:5.4.0',
  'com.squareup.okio:okio-jvm:3.17.0',
  'org.jsoup:jsoup:1.22.2',
  'org.jspecify:jspecify:1.0.0',
  'org.jetbrains:annotations:13.0',
];
const R8 = 'com.android.tools:r8:9.6.3';

async function download(url) {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${url}: HTTP ${response.status}`);
  return Buffer.from(await response.arrayBuffer());
}

async function jar(coordinate, dir) {
  const [group, name, version] = coordinate.split(':');
  const file = path.join(dir, `${name}-${version}.jar`);
  if (fs.existsSync(file)) return file;
  const base = group === 'com.android.tools' ? GOOGLE : CENTRAL;
  const url = `${base}/${group.replaceAll('.', '/')}/${name}/${version}/${name}-${version}.jar`;
  const [body, sha1] = await Promise.all([download(url), download(`${url}.sha1`)]);
  const actual = crypto.createHash('sha1').update(body).digest('hex');
  if (!sha1.toString().trim().startsWith(actual)) throw new Error(`${url}: checksum mismatch`);
  fs.writeFileSync(`${file}.part`, body);
  fs.renameSync(`${file}.part`, file);
  return file;
}

export async function toolchain() {
  const dir = process.env.PARITY_TOOLS || path.join(os.homedir(), '.cache', 'dexvm-parity');
  fs.mkdirSync(dir, { recursive: true });
  const all = (list) => Promise.all(list.map((c) => jar(c, dir)));
  const [compiler, libraries, [plugin, r8]] = await Promise.all([
    all(COMPILER),
    all(LIBRARIES),
    all([SERIALIZATION_PLUGIN, R8]),
  ]);
  return { compiler, libraries, plugin, r8 };
}
