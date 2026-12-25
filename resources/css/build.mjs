// Builds public/tailwind.css from the classes in resources/views:
//   npm install --no-save tailwindcss @tailwindcss/node @tailwindcss/oxide && node resources/css/build.mjs
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { compile, optimize } from '@tailwindcss/node';
import { Scanner } from '@tailwindcss/oxide';

const here = dirname(fileURLToPath(import.meta.url));
const compiler = await compile(readFileSync(resolve(here, 'tailwind.css'), 'utf8'), {
    base: here,
    onDependency() {},
});
const scanner = new Scanner({
    sources: [{ base: resolve(here, '../views'), pattern: '**/*.html', negated: false }],
});
const css = optimize(compiler.build(scanner.scan()), { minify: true }).code;

writeFileSync(resolve(here, '../../public/tailwind.css'), css);
console.log(`public/tailwind.css: ${css.length} bytes`);
