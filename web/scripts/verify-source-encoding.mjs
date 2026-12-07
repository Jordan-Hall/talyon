import {readdir, readFile} from 'node:fs/promises';
import {fileURLToPath} from 'node:url';
import path from 'node:path';

const root = fileURLToPath(new URL('../', import.meta.url));
const decoder = new TextDecoder('utf-8', {fatal: true});
const extensions = new Set(['.ts', '.tsx', '.css', '.js', '.mjs', '.json', '.html']);
const failures = [];
let checked = 0;

async function verify(file) {
  try {
    decoder.decode(await readFile(file));
    checked++;
  } catch (error) {
    failures.push(`${path.relative(root, file)}: ${error.message}`);
  }
}

async function walk(directory) {
  const entries = await readdir(directory, {withFileTypes: true});
  for (const entry of entries.sort((left, right) => left.name.localeCompare(right.name))) {
    const file = path.join(directory, entry.name);
    if (entry.isDirectory()) await walk(file);
    else if (entry.isFile() && extensions.has(path.extname(file))) await verify(file);
  }
}

await walk(path.join(root, 'src'));
await walk(path.join(root, 'scripts'));
await verify(path.join(root, 'index.html'));
if (failures.length) {
  for (const failure of failures) process.stderr.write(`${failure}\n`);
  process.exitCode = 1;
} else {
  process.stdout.write(`UTF-8 source check passed (${checked} files).\n`);
}
