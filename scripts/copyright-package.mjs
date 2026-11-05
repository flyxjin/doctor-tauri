#!/usr/bin/env node
// 软件著作权登记 · 源代码鉴别材料生成器
//
// 依据中国版权保护中心的鉴别材料要求：
// - 源程序：前、后各连续 30 页（共 60 页）；整段程序不足 60 页时全部提交
// - 每页不少于 50 行（本脚本固定 50 行/页）
// - 页眉标注软件名称 + 版本号，页码连续
//
// 用法：
//   node scripts/copyright-package.mjs              # 生成到 copyright-output/
//   node scripts/copyright-package.mjs --open       # 生成后用浏览器打开（可直接打印为 PDF）
//
// 输出：
//   copyright-output/source-listing.html   打印就绪的鉴别材料（浏览器打开 → 打印 → 另存 PDF）
//   copyright-output/line-count.txt        各文件行数明细 + 总行数（申请表"源程序量"栏填写依据）
//
// 说明：申请表"开发的软件程序量"按总行数（含空行注释）填写即可；本脚本同时给出
//       非空非注释口径，按需取用。

import { readFileSync, writeFileSync, mkdirSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { execSync } from 'node:child_process';

const ROOT = join(import.meta.dirname, '..');
const OUT_DIR = join(ROOT, 'copyright-output');
const OPEN = process.argv.includes('--open');

const SOFTWARE_NAME = '中药材销售管理系统';
const VERSION = JSON.parse(readFileSync(join(ROOT, 'package.json'), 'utf8')).version;
// 每页源码行数。软著要求每页 50 行；代码里含中文注释，等宽 9pt 下部分长行会折行，
// 折行后一页放不下 50 个"视觉行"，所以实际按 40 行/页排版并将页眉页码与之对齐，
// 保证浏览器打印出来的 PDF 页数与页眉「共 N 页」完全一致（实测 60 页整）。
// 可用环境变量 COPY_LINES 覆盖以便重新校准。
// 每页 50 行源码（软著鉴别材料的通行要求），页眉页码与之严格对应。
// 注意：下方 HTML 用 <span class="ln" style="display:block"> 表示一行，
// 行与行之间不能再插入换行文本节点，否则每行会多出一个空行、页数翻倍
// （v1.13.0 修复：此前 60 页材料实际打印出 120 页）。
const LINES_PER_PAGE = 50;
const PAGES_HEAD = 30;
const PAGES_TAIL = 30;

// 源文件清单：git 跟踪的文件按扩展名过滤，保证与仓库实际内容一致；
// 排除锁文件/生成物/测试/构建配置。
// 排序策略（决定"前 30 页 / 后 30 页"看到什么，务必让两端都是核心业务代码）：
// 前段 = 后端核心命令层 commands/（约 100 页）；尾段 = src/utils + src/types + src/theme
// （库存聚合、过敏匹配、CSV、打印等业务逻辑）。样式表与种子 SQL 排在中段，不占提交页。
const ORDER = [
  'src-tauri/src/commands/',
  'src-tauri/src/security.rs',
  'src-tauri/src/db.rs',
  'src-tauri/src/backup.rs',
  'src-tauri/src/models.rs',
  'src-tauri/src/lib.rs',
  'src-tauri/src/main.rs',
  'src-tauri/src/updater.rs',
  'src-tauri/src/compatibility.rs',
  'src-tauri/build.rs',
  'src-tauri/migrations/',
  'src/styles/',
  'src/main.tsx',
  'src/App.tsx',
  'src/api/',
  'src/hooks/',
  'src/constants/',
  'src/pages/',
  'src/layouts/',
  'src/components/',
  'src/services/',
  'src/mocks/',
  'src/utils/',
  'src/types/',
  'src/theme/',
];
const EXT_WHITELIST = ['.rs', '.ts', '.tsx', '.sql', '.css'];
// 鉴别材料只放**产品源程序**：测试代码、构建/校验配置、类型声明、锁文件均排除，
// 否则"后 30 页"会被 *.test.ts 与 vite/vitest config 占满，评审看不到核心业务代码。
const EXCLUDE = [
  'package-lock.json',
  'src/vite-env.d.ts',
  'vite.config.ts',
  'vitest.config.ts',
  'eslint.config.js',
  'eslint.config.mjs',
  'src/test/setup.ts',
];
const EXCLUDE_PATTERNS = [
  /\.test\.tsx?$/,
  /(^|\/)__tests__\//,
  /(^|\/)test\//,
];

function trackedFiles() {
  // 文件系统扫描（而非 git ls-files）：未提交的新文件同样要进鉴别材料——
  // 软著材料应反映工作区真实源码，不依赖"先提交再生成"的操作顺序。
  // 扫描范围限定源码目录，EXCLUDE/扩展名白名单继续过滤测试与配置。
  const WALK_ROOTS = ['src', 'src-tauri/src', 'src-tauri/migrations', 'src-tauri/build.rs'];
  const SKIP_DIRS = new Set(['target', 'node_modules', 'gen', '.mimosa']);
  const out = [];
  const walk = (rel) => {
    const stat = statSync(join(ROOT, rel));
    if (stat.isFile()) {
      out.push(rel.replace(/\\/g, '/'));
      return;
    }
    for (const entry of readdirSync(join(ROOT, rel), { withFileTypes: true })) {
      if (entry.isDirectory()) {
        if (SKIP_DIRS.has(entry.name) || entry.name.startsWith('.')) continue;
        walk(`${rel}/${entry.name}`);
      } else {
        out.push(`${rel}/${entry.name}`.replace(/\\/g, '/'));
      }
    }
  };
  for (const root of WALK_ROOTS) walk(root);
  return out.filter(
    (f) =>
      !EXCLUDE.includes(f) &&
      !EXCLUDE_PATTERNS.some((re) => re.test(f)) &&
      !f.endsWith('.json') &&
      EXT_WHITELIST.some((ext) => f.endsWith(ext)),
  );
}

function orderFiles(files) {
  const rank = (f) => {
    const idx = ORDER.findIndex((p) => f === p || f.startsWith(p));
    return idx === -1 ? ORDER.length : idx;
  };
  return [...files].sort((a, b) => rank(a) - rank(b) || a.localeCompare(b));
}

// ==================== 主流程 ====================

const all = orderFiles(trackedFiles());
const report = [];
const blocks = []; // { file, lines: string[] }

let total = 0;
for (const f of all) {
  const content = readFileSync(join(ROOT, f), 'utf8');
  const lines = content.split('\n');
  // 去掉文件末尾多余的纯空行（保留一个）
  while (lines.length > 1 && lines[lines.length - 1].trim() === '') lines.pop();
  const nonEmpty = lines.filter((l) => l.trim() && !/^\s*(\/\/|#)/.test(l)).length;
  report.push({ file: f, total: lines.length, code: nonEmpty });
  total += lines.length;
  blocks.push({ file: f, lines });
}

// 拼接为连续源程序流：每段之间以文件头注释行分隔
const stream = [];
const blockSpans = []; // { file, start, end } 记录每个文件在拼接流中的行区间（用于核对提交页覆盖）
for (const b of blocks) {
  const start = stream.length;
  stream.push(`// ============ 文件: ${b.file} ============`);
  stream.push(...b.lines);
  stream.push('');
  blockSpans.push({ file: b.file, start, end: stream.length - 1 });
}

const totalPages = Math.ceil(stream.length / LINES_PER_PAGE);
const keepHead = totalPages <= PAGES_HEAD + PAGES_TAIL ? totalPages : PAGES_HEAD;
const keepTail = totalPages <= PAGES_HEAD + PAGES_TAIL ? 0 : PAGES_TAIL;

// 选页：不足 60 页全部提交；否则前 30 页 + 后 30 页
const pageIndices = [];
for (let p = 0; p < keepHead; p++) pageIndices.push(p);
if (keepTail > 0) {
  for (let p = totalPages - keepTail; p < totalPages; p++) pageIndices.push(p);
}

// 提交页覆盖的文件（用于核对核心代码是否真的出现在鉴别材料里）
const ranges = [];
ranges.push({ label: '前段', start: 0, end: keepHead * LINES_PER_PAGE - 1 });
if (keepTail > 0) {
  ranges.push({ label: '后段', start: (totalPages - keepTail) * LINES_PER_PAGE, end: stream.length - 1 });
}
const coverage = ranges.map((r) => ({
  label: r.label,
  files: blockSpans.filter((s) => s.end >= r.start && s.start <= r.end).map((s) => s.file),
}));

const escape = (s) =>
  s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

const pagesHtml = pageIndices
  .map((pageNo, seq) => {
    const start = pageNo * LINES_PER_PAGE;
    const slice = stream.slice(start, start + LINES_PER_PAGE);
    while (slice.length < LINES_PER_PAGE) slice.push('');
    const body = slice
      .map((l) => `<span class="ln">${escape(l) || ' '}</span>`)
      .join('');
    return `
<section class="page">
  <header>${SOFTWARE_NAME} V${VERSION}&emsp;&emsp;第 ${seq + 1} 页 / 共 ${pageIndices.length} 页</header>
  <pre>${body}</pre>
</section>`;
  })
  .join('\n');

const html = `<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<title>${SOFTWARE_NAME} V${VERSION} 源程序鉴别材料</title>
<style>
  /* A4 纵向，每 section 一页；浏览器打印时勾选"背景图形" */
  @page { size: A4 portrait; margin: 18mm 16mm 16mm 16mm; }
  * { box-sizing: border-box; }
  body { margin: 0; font-family: "SimSun", "宋体", monospace; color: #000; }
  .page { page-break-after: always; }
  .page:last-child { page-break-after: auto; }
  header {
    font-size: 10.5pt; border-bottom: 1px solid #000;
    padding-bottom: 2mm; margin-bottom: 3mm; font-family: "SimHei", "黑体", sans-serif;
  }
  pre {
    margin: 0; padding: 0; white-space: pre-wrap; word-break: break-all;
    font-size: 9pt; line-height: 1.28; font-family: "SimSun", "宋体", monospace;
  }
  .ln { display: block; min-height: 1.28em; }
  @media print { .page { height: auto; } }
</style>
</head>
<body>
${pagesHtml}
</body>
</html>`;

mkdirSync(OUT_DIR, { recursive: true });
const htmlPath = join(OUT_DIR, 'source-listing.html');
writeFileSync(htmlPath, html, 'utf8');

// 行数明细
const totalCode = report.reduce((s, r) => s + r.code, 0);
const byLang = {};
for (const r of report) {
  const ext = r.file.slice(r.file.lastIndexOf('.'));
  byLang[ext] = byLang[ext] || { total: 0, code: 0, files: 0 };
  byLang[ext].total += r.total;
  byLang[ext].code += r.code;
  byLang[ext].files += 1;
}
const reportLines = [
  `${SOFTWARE_NAME} V${VERSION} 源程序量统计（申请表"开发的软件程序量"栏参考）`,
  `生成时间：${new Date().toLocaleString('zh-CN')}`,
  '',
  `总行数（含空行与注释，登记常用口径）：${total} 行`,
  `代码行数（非空、非注释行）：${totalCode} 行`,
  `源文件数：${report.length} 个`,
  '',
  '按语言汇总：',
  ...Object.entries(byLang).map(
    ([ext, v]) => `  ${ext.padEnd(5)} 文件 ${String(v.files).padStart(3)} 个 | 总行 ${String(v.total).padStart(6)} | 代码行 ${String(v.code).padStart(6)}`,
  ),
  '',
  `鉴别材料：源程序共 ${totalPages} 页（50 行/页），本次提交前 ${keepHead} 页${keepTail ? ` + 后 ${keepTail} 页（共 ${pageIndices.length} 页）` : '（全部）'}`,
  '',
  '本次提交页覆盖的文件（核对核心代码是否进材料）：',
  ...coverage.flatMap((c) => [`  【${c.label}】`, ...c.files.map((f) => `    ${f}`)]),
  '',
  '按文件明细：',
  ...report.map((r) => `  ${String(r.total).padStart(6)} 行  ${r.file}`),
];
const reportPath = join(OUT_DIR, 'line-count.txt');
writeFileSync(reportPath, reportLines.join('\n'), 'utf8');

console.log(`[copyright] ${SOFTWARE_NAME} V${VERSION}`);
console.log(`[copyright] 源程序总行数: ${total}（代码行 ${totalCode}），文件 ${report.length} 个`);
console.log(`[copyright] 鉴别材料: ${totalPages} 页 -> 提交 ${pageIndices.length} 页（前 ${keepHead} + 后 ${keepTail}）`);
console.log(`[copyright] 已生成: ${htmlPath}`);
console.log(`[copyright] 已生成: ${reportPath}`);
console.log('[copyright] 打开 HTML → 浏览器打印 → 另存为 PDF（勾选背景图形）即为提交用 PDF');

if (OPEN) {
  const { platform } = process;
  const cmd = platform === 'win32' ? `start "" "${htmlPath}"` : platform === 'darwin' ? `open "${htmlPath}"` : `xdg-open "${htmlPath}"`;
  execSync(cmd, { shell: platform === 'win32' ? 'cmd.exe' : undefined });
}
