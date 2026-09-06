// Генерация TS-типов IPC из Rust (ts-rs, §3.1 архитектуры): один источник правды, snake_case везде.
// 1) удалить src/bridge/ipc/; 2) cargo test … export_bindings по трём крейтам с TS_RS_EXPORT_DIR;
// 3) собрать индекс src/bridge/ipc-types.ts; 4) число файлов = число строк индекса; tsc --noEmit.
import { rmSync, readdirSync, writeFileSync, existsSync, mkdirSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import path from 'node:path';
import os from 'node:os';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const out = path.join(root, 'src', 'bridge', 'ipc');
const index = path.join(root, 'src', 'bridge', 'ipc-types.ts');

rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });

const cargoBin = path.join(os.homedir(), '.cargo', 'bin');
const env = { ...process.env, TS_RS_EXPORT_DIR: out, PATH: `${cargoBin}${path.delimiter}${process.env.PATH || ''}` };
const crates = ['pc-contract', 'pc-tail', 'pc-core'];
const args = ['test', ...crates.flatMap((c) => ['-p', c]), '--features', crates.map((c) => `${c}/ts-export`).join(','), 'export_bindings'];
console.log('> cargo', args.join(' '));
const r = spawnSync('cargo', args, { cwd: path.join(root, 'src-tauri'), env, stdio: 'inherit', shell: true });
if (r.status !== 0) {
  console.error('gen-ipc: cargo test завершился с кодом', r.status);
  process.exit(r.status ?? 1);
}

const files = readdirSync(out)
  .filter((f) => f.endsWith('.ts'))
  .sort((a, b) => a.localeCompare(b));
const lines = files.map((f) => {
  const name = f.replace(/\.ts$/, '');
  return `export type { ${name} } from './ipc/${name}';`;
});
const header = '// Сгенерировано tools/gen-ipc.mjs (ts-rs). Не править руками: npm run gen:ipc.\n';
writeFileSync(index, header + lines.join('\n') + '\n');
if (files.length !== lines.length || files.length === 0) {
  console.error(`gen-ipc: файлов ${files.length}, строк индекса ${lines.length}`);
  process.exit(1);
}
console.log(`gen-ipc: ${files.length} типов → ${path.relative(root, index)}`);

const tsc = spawnSync(process.execPath, [path.join(root, 'node_modules', 'typescript', 'bin', 'tsc'), '--noEmit'], {
  cwd: root,
  stdio: 'inherit',
});
if (tsc.status !== 0) {
  console.error('gen-ipc: tsc --noEmit не прошёл');
  process.exit(tsc.status ?? 1);
}
if (!existsSync(index)) process.exit(1);
console.log('gen-ipc: ok');
