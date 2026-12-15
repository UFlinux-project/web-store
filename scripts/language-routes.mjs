import { readdir, writeFile } from 'node:fs/promises';
import { join, relative, resolve, sep } from 'node:path';

const root = resolve(process.argv[2] ?? 'dist');
const routes = new Set();
async function walk(directory) {
  for (const entry of await readdir(directory, { withFileTypes: true })) {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) await walk(path);
    else if (entry.isFile() && entry.name.endsWith('.html')) {
      const file = '/' + relative(root, path).split(sep).map(encodeURIComponent).join('/');
      // Cloudflare Pages serves app detail files at extensionless URLs.
      const route = file.replace(/(^|\/)index\.html$/, '$1').replace(/\.html$/, '');
      if (!/(^|\/)(?:languages\/|404\/?)$/.test(route)) routes.add(route);
    }
  }
}
await walk(root);
await writeFile(join(root, 'assets', 'language-routes.json'), JSON.stringify([...routes].sort()));
