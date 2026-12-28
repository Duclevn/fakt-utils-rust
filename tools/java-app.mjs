// Where the Java app is that the comparisons run against: PARITY_JAVA, or Fakt-utils-release beside this repository.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));

export const javaApp = (process.env.PARITY_JAVA || path.resolve(here, '../../Fakt-utils-release')).replaceAll('\\', '/');

/** Its command line: PARITY_CLI, or the one built there of the version that this repository follows. */
export function javaCli() {
  if (process.env.PARITY_CLI) return process.env.PARITY_CLI;
  const upstream = fs.readFileSync(path.join(here, '../port-java-to-rust/UPSTREAM.toml'), 'utf8');
  const version = /^\[java-app\][^[]*?^version\s*=\s*"([^"]+)"/m.exec(upstream)[1];
  const jar = `${javaApp}/facturx-cli/target/fakt-utils-cli-${version}.jar`;
  if (!fs.existsSync(jar)) throw new Error(`There is no ${jar}. Build Java ${version} there, or name the file in PARITY_CLI.`);
  return jar;
}
