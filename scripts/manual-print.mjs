#!/usr/bin/env node
/**
 * 用户操作手册打印版生成器（软著「文档鉴别材料」用）
 *
 * 为什么需要它：软著要求文档材料按 A4 纸打印、每页有软件名称/版本号页眉与连续页码。
 * Markdown 直接打印既没有页眉页码，也无法控制分页。本脚本把 docs/用户操作手册.md
 * 渲染为固定版式的 HTML，每页顶部输出「软件名 V版本 文档名 第 N 页 / 共 M 页」，
 * 浏览器打印（另存为 PDF）后即为可提交的文档鉴别材料。
 *
 * 用法：node scripts/manual-print.mjs
 * 输出：copyright-output/manual-print.html
 */
import { readFileSync, writeFileSync, mkdirSync, existsSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
const pkg = JSON.parse(readFileSync(join(ROOT, 'package.json'), 'utf8'));
const VERSION = pkg.version;
const SOFTWARE_NAME = '中药材销售管理系统';
const DOC_NAME = '用户操作手册';
const SRC = join(ROOT, 'docs', '用户操作手册.md');
const OUT_DIR = join(ROOT, 'copyright-output');
const OUT = join(OUT_DIR, 'manual-print.html');

/**
 * 每页可容纳的排版行数。A4 正文区约 263mm 高，11pt 宋体、行高 1.7 时一行约 6.6mm，
 * 理论 ~40 行；扣掉标题上下留白与表格行距，取 34 行/页更接近实际打印效果，
 * 避免估算偏乐观导致浏览器打印时内容溢出到下一页。
 */
const LINES_PER_PAGE = 34;
/** 一个中文字符约等于的排版列数，用于估算折行 */
const COLS = 44;

const md = readFileSync(SRC, 'utf8').replace(/\r\n/g, '\n');

const esc = (s) =>
  s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

/** 行内标记：**粗体**、`代码` */
const inline = (s) =>
  esc(s)
    .replace(/\*\*(.+?)\*\*/g, '<b>$1</b>')
    .replace(/`([^`]+)`/g, '<code>$1</code>');

/** 估算一段文本占用的排版行数 */
const lines = (text, cols = COLS) => Math.max(1, Math.ceil([...text].length / cols));

// ---------- 1. Markdown → 块列表 ----------
const blocks = [];
const linesArr = md.split('\n');
for (let i = 0; i < linesArr.length; i++) {
  const raw = linesArr[i];
  const t = raw.trim();
  if (!t) continue;
  if (t === '---') { blocks.push({ kind: 'hr', units: 0.5 }); continue; }
  if (t.startsWith('### ')) {
    blocks.push({ kind: 'h3', html: `<h3>${inline(t.slice(4))}</h3>`, units: 2.2 });
    continue;
  }
  if (t.startsWith('## ')) {
    const title = t.slice(3);
    blocks.push({
      kind: 'h2',
      html: `<h2>${inline(title)}</h2>`,
      units: 2.6,
      // 封面（标题+版本信息表）与目录、目录与正文各分页，符合提交材料的观感
      forceBreak: title === '目录' || /^1\. /.test(title),
    });
    continue;
  }
  if (t.startsWith('# ')) {
    blocks.push({ kind: 'h1', html: `<h1>${inline(t.slice(2))}</h1>`, units: 3 });
    continue;
  }
  if (t.startsWith('|')) {
    // 收集整张表格
    const rows = [];
    while (i < linesArr.length && linesArr[i].trim().startsWith('|')) {
      rows.push(linesArr[i].trim());
      i++;
    }
    i--;
    const cells = (r) => r.replace(/^\||\|$/g, '').split('|').map((c) => c.trim());
    const isSep = (r) => /^\|[\s:|-]+\|$/.test(r);
    const header = cells(rows[0]);
    const body = rows.slice(1).filter((r) => !isSep(r)).map(cells);
    // 表格按列宽均分估算：10pt 下一行约 48 个汉字宽，单列可用 48/n 字
    const rowUnits = (r) => {
      const perCol = Math.max(6, Math.floor(48 / Math.max(1, r.length)));
      return Math.max(1, ...r.map((c) => Math.ceil([...c].length / perCol)));
    };
    const thead = `<thead><tr>${header.map((c) => `<th>${inline(c)}</th>`).join('')}</tr></thead>`;
    const tableHtml = (chunk) =>
      `<table>${thead}<tbody>${chunk
        .map((r) => `<tr>${r.map((c) => `<td>${inline(c)}</td>`).join('')}</tr>`)
        .join('')}</tbody></table>`;
    // 长表格按页容量切片，每片重复表头，避免单块超出一页被浏览器截断
    const CAP = LINES_PER_PAGE - 3;
    let chunk = [];
    let chunkUnits = 0;
    for (const r of body) {
      const u = rowUnits(r);
      if (chunk.length && chunkUnits + u > CAP) {
        blocks.push({ kind: 'table', html: tableHtml(chunk), units: 1 + chunkUnits });
        chunk = [];
        chunkUnits = 0;
      }
      chunk.push(r);
      chunkUnits += u;
    }
    if (chunk.length) blocks.push({ kind: 'table', html: tableHtml(chunk), units: 1 + chunkUnits });
    continue;
  }
  if (/^[-*] /.test(t)) {
    const items = [];
    while (i < linesArr.length && /^\s*[-*] /.test(linesArr[i])) {
      items.push(linesArr[i].trim().slice(2));
      i++;
    }
    i--;
    blocks.push({
      kind: 'ul',
      html: `<ul>${items.map((it) => `<li>${inline(it)}</li>`).join('')}</ul>`,
      units: items.reduce((a, it) => a + lines(it, 40) * 0.95, 0) + 0.4,
    });
    continue;
  }
  if (/^\d+\. /.test(t)) {
    const items = [];
    while (i < linesArr.length && /^\d+\. /.test(linesArr[i].trim())) {
      items.push(linesArr[i].trim().replace(/^\d+\.\s*/, ''));
      i++;
    }
    i--;
    blocks.push({
      kind: 'ol',
      html: `<ol>${items.map((it) => `<li>${inline(it)}</li>`).join('')}</ol>`,
      units: items.reduce((a, it) => a + lines(it, 40), 0),
    });
    continue;
  }
  blocks.push({ kind: 'p', html: `<p>${inline(t)}</p>`, units: lines(t) * 1.0 + 0.3 });
}

// ---------- 2. 分页 ----------
const pages = [];
let cur = [];
let used = 0;
let started = false;
const CAPACITY = LINES_PER_PAGE;
for (const b of blocks) {
  const need = b.units;
  // 章标题不与正文分离：剩余空间不足 6 行时提前换页
  const keepWithNext = b.kind === 'h2' || b.kind === 'h1';
  const shouldBreak =
    started &&
    (b.forceBreak || used + need > CAPACITY || (keepWithNext && used + need + 5 > CAPACITY));
  if (shouldBreak) {
    pages.push(cur);
    cur = [];
    used = 0;
  }
  started = true;
  cur.push(b);
  used += need;
}
if (cur.length) pages.push(cur);

// ---------- 3. 输出 HTML ----------
const pageHtml = pages
  .map((blocksOfPage, idx) => {
    const header = `${esc(SOFTWARE_NAME)} V${VERSION} ${esc(DOC_NAME)}　第 ${idx + 1} 页 / 共 ${pages.length} 页`;
    const body = blocksOfPage.map((b) => b.html).join('\n');
    return `  <section class="page">
    <div class="doc-header">${header}</div>
    <div class="doc-body">
${body}
    </div>
  </section>`;
  })
  .join('\n');

const html = `<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="utf-8" />
<title>${SOFTWARE_NAME} V${VERSION} ${DOC_NAME}</title>
<style>
  @page { size: A4; margin: 18mm 16mm 16mm 16mm; }
  * { box-sizing: border-box; }
  body { margin: 0; background: #f2f2f2; font-family: "SimSun", "宋体", "Microsoft YaHei", sans-serif; }
  .page {
    width: 210mm; min-height: 297mm; padding: 16mm 14mm 14mm 14mm; margin: 8mm auto;
    background: #fff; box-shadow: 0 1px 6px rgba(0,0,0,.15); page-break-after: always;
    position: relative; font-size: 11pt; line-height: 1.7; color: #000;
  }
  .page:last-child { page-break-after: auto; }
  .doc-header { font-size: 9pt; color: #333; border-bottom: .6pt solid #333; padding-bottom: 2mm; margin-bottom: 4mm; }
  h1 { font-size: 19pt; text-align: center; margin: 6mm 0 5mm; }
  h2 { font-size: 14pt; margin: 4mm 0 2mm; padding-bottom: 1mm; border-bottom: .5pt solid #999; }
  h3 { font-size: 12pt; margin: 3mm 0 1.5mm; }
  p { margin: 0 0 2mm; text-align: justify; }
  ul, ol { margin: 0 0 2mm; padding-left: 7mm; }
  li { margin-bottom: .8mm; }
  table { border-collapse: collapse; width: 100%; margin: 1mm 0 3mm; font-size: 10pt; }
  th, td { border: .5pt solid #666; padding: 1mm 2mm; text-align: left; vertical-align: top; }
  th { background: #eee; }
  code { font-family: "Consolas", "Courier New", monospace; font-size: 9.5pt; background: #f4f4f4; padding: 0 1mm; }
  hr { border: 0; border-top: .4pt solid #bbb; margin: 2mm 0; }
  @media print {
    body { background: #fff; }
    .page { margin: 0; box-shadow: none; width: auto; min-height: auto; padding: 0; }
  }
</style>
</head>
<body>
${pageHtml}
</body>
</html>
`;

if (!existsSync(OUT_DIR)) mkdirSync(OUT_DIR, { recursive: true });
writeFileSync(OUT, html, 'utf8');
console.log(`[manual] ${DOC_NAME} V${VERSION}: ${blocks.length} 个内容块 -> ${pages.length} 页`);
console.log(`[manual] 已生成: ${OUT}`);
console.log('[manual] 打开 HTML → 浏览器打印 → 另存为 PDF（纸张 A4、边距默认、勾选背景图形）即为文档鉴别材料');
