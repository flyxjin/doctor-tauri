#!/usr/bin/env node
// 版本号同步脚本：以 package.json 为单一来源（SSOT），同步到其他需要版本号的文件
//
// 用法：
//   node scripts/sync-version.mjs
//   或通过 npm script:  npm run version:sync
//   node scripts/sync-version.mjs --check   # 只读漂移门禁（CI 用，发现漂移退出码 1）
//
// 同步目标：
//   1. src-tauri/Cargo.toml        —— Rust crate version（CARGO_PKG_VERSION 编译期注入）
//   2. install.bat                  —— NSIS 安装脚本 APP_VERSION 变量
//   3. distrib/install.bat          —— 分发目录的安装脚本
//   4. package-lock.json            —— 根条目与 packages[""] 的 version（仅改这两处，其余原样保留）
//
// --check 模式另对以下「固定锚点」做只读一致性校验（不修改文件）：
//   README.md（标题 / 安装包路径）、docs/软著申请指南.md（登记版本 / 申请表版本号）、
//   docs/用户操作手册.md（软件版本 / 文档版本）、docs/ROADMAP.md（当前版本）、
//   docs/ARCHITECTURE.md（最后更新版本）、copyright-output/*.html（鉴别材料页眉）。
//   版本升版流程：改 package.json → npm run version:sync → npm run copyright →
//   同步上述文档锚点 → CI 会自动跑 --check 拦截遗漏。
//
// 注意：tauri.conf.json 已移除 version 字段，Tauri 2 会自动回退到 Cargo.toml 版本号。
// CHANGELOG.md 由人工维护（含日期与变更说明），不在自动同步范围内。

import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';

const __dirname = dirname(fileURLToPath(import.meta.url));
const root = join(__dirname, '..');
const CHECK_ONLY = process.argv.includes('--check');
const drift = [];

/** 同步写回；--check 模式下只记录漂移，不落盘 */
function applyChange(rel, target, out) {
  const label = `${rel}: ${target}`;
  if (CHECK_ONLY) {
    drift.push(`${label}（与 package.json 的 ${version} 不一致，请执行 npm run version:sync）`);
  } else {
    writeFileSync(join(root, rel), out, 'utf8');
    console.log(`[sync-version] ${label}: 已同步到 ${version}`);
  }
}

const pkg = JSON.parse(readFileSync(join(root, 'package.json'), 'utf8'));
const version = pkg.version;

if (!version || !/^\d+\.\d+\.\d+/.test(version)) {
  console.error(`[sync-version] package.json 版本号无效: ${version}`);
  process.exit(1);
}

console.log(`[sync-version] SSOT 版本号: ${version}`);

// 1. Cargo.toml
const cargoPath = join(root, 'src-tauri', 'Cargo.toml');
const cargoSrc = readFileSync(cargoPath, 'utf8');
const cargoOut = cargoSrc.replace(
  /^version\s*=\s*".*"/m,
  `version = "${version}"`,
);
if (cargoSrc === cargoOut) {
  console.log('[sync-version] Cargo.toml: 已是最新');
} else {
  applyChange('src-tauri/Cargo.toml', 'crate version', cargoOut);
}

// 2 & 3. install.bat (根目录 + distrib/)
for (const rel of ['install.bat', 'distrib/install.bat']) {
  const batPath = join(root, rel);
  let batSrc;
  try {
    batSrc = readFileSync(batPath, 'utf8');
  } catch {
    console.warn(`[sync-version] 跳过不存在的文件: ${rel}`);
    continue;
  }
  // 替换 set "APP_VERSION=x.y.z"
  let batOut = batSrc.replace(
    /set\s+"APP_VERSION=\d+\.\d+\.\d+[^"]*"/,
    `set "APP_VERSION=${version}"`,
  );
  // 替换 Set-ItemProperty [-Path <key>] -Name 'DisplayVersion' -Value 'x.y.z'
  // 实际 bat 写法是 `Set-ItemProperty -Path $key -Name 'DisplayVersion'`，
  // -Path 与 -Name 之间可省略，两种形态都要匹配
  batOut = batOut.replace(
    /(Set-ItemProperty\s+(?:-Path\s+\S+\s+)?-Name\s+'DisplayVersion'\s+-Value\s+)'[^']+'/g,
    `$1'${version}'`,
  );
  if (batSrc === batOut) {
    console.log(`[sync-version] ${rel}: 已是最新`);
  } else {
    applyChange(rel, 'APP_VERSION / DisplayVersion', batOut);
  }
}

// 4. package-lock.json：只改根条目与 packages[""] 的 version，其余字段与排版一律不动
const lockPath = join(root, 'package-lock.json');
let lockSrc;
try {
  lockSrc = readFileSync(lockPath, 'utf8');
} catch {
  console.warn('[sync-version] 跳过不存在的文件: package-lock.json');
}
if (lockSrc) {
  let lock;
  try {
    lock = JSON.parse(lockSrc);
  } catch {
    console.warn('[sync-version] package-lock.json: JSON 解析失败，已跳过，请人工检查');
  }
  const lockRootVersion = lock?.packages?.['']?.version;
  if (lock && (lock.name !== pkg.name || typeof lock.version !== 'string' || typeof lockRootVersion !== 'string')) {
    console.warn('[sync-version] package-lock.json: 结构不符合预期（name/version/packages[""]），已跳过，请人工检查');
  } else if (lock) {
    // 以「"name": "<包名>" 后紧跟的 version」为锚点，保留原缩进，只替换版本号字面量
    const escapedName = pkg.name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    const lockVersionPattern = new RegExp(
      `("name"\\s*:\\s*"${escapedName}",\\s*\\n\\s*)("version"\\s*:\\s*")[^"]*(")`,
      'g',
    );
    const hits = lockSrc.match(lockVersionPattern)?.length ?? 0;
    const lockOut = lockSrc.replace(lockVersionPattern, `$1$2${version}$3`);
    if (hits !== 2) {
      console.warn(
        `[sync-version] package-lock.json: 预期 2 处版本字段，实际匹配 ${hits} 处，已跳过，请人工检查`,
      );
    } else if (lockSrc === lockOut) {
      console.log('[sync-version] package-lock.json: 已是最新');
    } else {
      applyChange('package-lock.json', '根版本字段', lockOut);
    }
  }
}

// ---- 文档 / 鉴别材料固定锚点漂移门禁（--check 模式始终执行）----
const ANCHORS = [
  ['README.md', /^# 中药材销售管理系统 V(\d+\.\d+\.\d+)/m, 'README 标题版本'],
  ['README.md', /NSIS 安装包[^\n]*?_(\d+\.\d+\.\d+)_x64-setup\.exe/, 'README 安装包版本'],
  ['docs/软著申请指南.md', /^> \*\*登记版本：V(\d+\.\d+\.\d+)/m, '指南登记版本'],
  ['docs/软著申请指南.md', /^\| 版本号 \| V(\d+\.\d+\.\d+) \|/m, '申请表版本号'],
  ['docs/用户操作手册.md', /^\| 软件版本 \| V(\d+\.\d+\.\d+) \|/m, '手册软件版本'],
  ['docs/用户操作手册.md', /^\| 文档版本 \| V(\d+\.\d+\.\d+) \|/m, '手册文档版本'],
  ['docs/ROADMAP.md', /^# Tauri 版路线图（当前 V(\d+\.\d+\.\d+)）/m, '路线图当前版本'],
  ['docs/ARCHITECTURE.md', /^\*最后更新：\d{4}-\d{2}-\d{2}（对应 V(\d+\.\d+\.\d+)/m, '架构文档版本'],
  ['copyright-output/manual-print.html', /class="doc-header">中药材销售管理系统 V(\d+\.\d+\.\d+) /, '手册鉴别材料页眉'],
  ['copyright-output/source-listing.html', /<header>中药材销售管理系统 V(\d+\.\d+\.\d+)&emsp;/, '源程序鉴别材料页眉'],
];

if (CHECK_ONLY) {
  for (const [rel, pattern, label] of ANCHORS) {
    const abs = join(root, rel);
    if (!existsSync(abs)) {
      drift.push(`${label}（文件缺失：${rel}）`);
      continue;
    }
    const text = readFileSync(abs, 'utf8');
    const match = text.match(pattern);
    if (!match) {
      drift.push(`${label}（未在 ${rel} 找到锚点，格式可能已改动，请人工核对）`);
    } else if (match[1] !== version) {
      drift.push(`${label}（${rel} 为 V${match[1]}，应为 V${version}）`);
    }
  }
  if (drift.length) {
    console.error(`[sync-version] ❌ 版本漂移检查失败（SSOT=${version}），共 ${drift.length} 处：`);
    for (const d of drift) console.error(`  - ${d}`);
    process.exit(1);
  }
  console.log(`[sync-version] ✅ 版本漂移检查通过（SSOT=${version}；同步目标 + ${ANCHORS.length} 个文档/鉴别材料锚点一致）`);
} else {
  console.log('[sync-version] 完成。CHANGELOG.md 与 tauri.conf.json 请人工维护。');
  console.log('[sync-version] 提示：文档锚点请用 node scripts/sync-version.mjs --check 验证（CI 自动执行）。');
}
