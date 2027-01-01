#!/usr/bin/env node
// 一键发布脚本（GitHub 为主仓库，构建与双端发布全部交给 GitHub Actions）
//
// 本地只做三件事：预检 → 推送 master 到 GitHub → 打 tag 并推送到 GitHub。
// 之后的构建与发布由流水线自动衔接：
//   CI（ci.yml）通过 → Sync to Gitee（sync-gitee.yml）同步 master 与 v* 标签到 Gitee
//   Release（release.yml）构建 Windows 安装包 → GitHub Release → 同步 Gitee Release
//
// 用法：
//   npm run release                # 预检并推送 master + tag，触发 Actions 发布
//   npm run release -- --dry-run   # 只打印计划，不做任何推送
//   npm run release -- --force     # 重打已有 tag（强制更新远端 tag，触发重发）
//
// 前置条件：
//   1. 位于 master 分支且工作区干净
//   2. package.json / Cargo.toml / CHANGELOG.md 版本一致
//   3. 已配置 GitHub 远端（origin 或 github）并具备推送权限
//   4. GitHub 仓库 Secrets 已配置 GITEE_TOKEN（用于同步 Gitee；未配置时 Gitee 步骤跳过）

import { execSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

const REPO_ROOT = join(import.meta.dirname, '..');
const GITHUB_URL = 'https://github.com/flyxjin/doctor-tauri';
const GITEE_URL = 'https://gitee.com/flyxjin/doctor-tauri';

const args = new Set(process.argv.slice(2));
const DRY_RUN = args.has('--dry-run');
const FORCE = args.has('--force');

const log = (...m) => console.log('[release]', ...m);
const die = (msg) => {
  console.error(`[release] ❌ ${msg}`);
  process.exit(1);
};

function git(cmd, { inherit = false } = {}) {
  const out = execSync(`git ${cmd}`, {
    cwd: REPO_ROOT,
    encoding: 'utf8',
    stdio: inherit ? 'inherit' : 'pipe',
  });
  return inherit ? '' : out.trim();
}

/** 解析 GitHub 远端名：优先 origin（指向 github.com），否则兼容旧配置的 github 远端 */
function resolveGithubRemote() {
  const remotes = git('remote').split('\n').filter(Boolean);
  for (const name of ['origin', 'github']) {
    if (!remotes.includes(name)) continue;
    const url = git(`remote get-url ${name}`);
    if (/github\.com[:/]flyxjin\/doctor-tauri/i.test(url)) return name;
  }
  die('未找到指向 github.com/flyxjin/doctor-tauri 的远端（origin 或 github），请先配置');
}

/** 从 CHANGELOG 提取指定版本的发布说明（## [x.y.z] 起到下一个 ## 或分隔线止） */
function extractChangelogSection(changelog, version) {
  const lines = changelog.split('\n');
  const start = lines.findIndex((l) => l.startsWith(`## [${version}]`));
  if (start < 0) return '';
  const rest = lines.slice(start + 1);
  const end = rest.findIndex((l) => /^## \[|^---\s*$/.test(l));
  return [lines[start], ...(end < 0 ? rest : rest.slice(0, end))].join('\n').trim();
}

function main() {
  const pkg = JSON.parse(readFileSync(join(REPO_ROOT, 'package.json'), 'utf8'));
  const version = pkg.version;
  const tag = `v${version}`;
  log(`目标版本：${tag}`);

  // ---- 1. 预检 ----
  const branch = git('rev-parse --abbrev-ref HEAD');
  if (branch !== 'master') die(`必须在 master 分支发布，当前在 ${branch}`);
  const dirty = git('status --porcelain');
  if (dirty) {
    if (DRY_RUN) {
      log('⚠️ 工作区存在未提交改动（正式发布会中止，请先提交）');
    } else {
      die('工作区存在未提交改动，请先提交（git status 查看）');
    }
  }

  // 版本一致性：package.json ↔ Cargo.toml ↔ CHANGELOG
  const cargoToml = readFileSync(join(REPO_ROOT, 'src-tauri', 'Cargo.toml'), 'utf8');
  const cargoVersion = cargoToml.match(/^version\s*=\s*"([^"]+)"/m)?.[1] || '';
  if (!cargoVersion) die('无法从 src-tauri/Cargo.toml 读取 version 字段');
  if (cargoVersion !== version) {
    die(`版本漂移：package.json=${version}，Cargo.toml=${cargoVersion}；请先执行 npm run version:sync`);
  }
  const changelog = readFileSync(join(REPO_ROOT, 'CHANGELOG.md'), 'utf8');
  const notes = extractChangelogSection(changelog, version);
  if (!notes) die(`CHANGELOG.md 缺少 [${version}] 条目，请先补写发布说明后再发布`);
  log(`预检通过：master 分支、版本一致（package.json / Cargo.toml / CHANGELOG[${version}]）`);

  const githubRemote = resolveGithubRemote();
  log(`GitHub 远端：${githubRemote}（${GITHUB_URL}）`);

  // ---- 2. 本地 tag 状态 ----
  const localTagExists = git('tag -l').split('\n').includes(tag);
  if (localTagExists) {
    const tagCommit = git(`rev-list -n 1 ${tag}`);
    const head = git('rev-parse HEAD');
    if (tagCommit !== head && !FORCE) {
      die(`标签 ${tag} 已存在且指向 ${tagCommit.slice(0, 7)}（当前 HEAD 为 ${head.slice(0, 7)}）；重发请加 --force`);
    }
  }

  // ---- 3. 远端 tag 状态（网络失败时跳过，交给 push 时校验）----
  let remoteTagExists = false;
  try {
    remoteTagExists = git(`ls-remote --tags ${githubRemote} refs/tags/${tag}`).length > 0;
  } catch {
    log('⚠️ 无法查询 GitHub 远端标签，继续执行（push 时会再次校验）');
  }
  if (remoteTagExists && !FORCE) {
    die(`GitHub 上已存在标签 ${tag}；重发请加 --force（会强制更新 tag 并触发 Release 工作流）`);
  }

  // ---- 4. 发布计划 ----
  log('发布计划：');
  log(`  1) git push ${githubRemote} master（推送代码，触发 CI → Sync to Gitee）`);
  log(`  2) ${localTagExists && FORCE ? '重建' : '创建'}标签 ${tag} 并推送 ${githubRemote}（触发 Release 工作流）`);
  log(`  3) GitHub Actions 自动完成：构建安装包 → GitHub Release → Gitee Release（${GITEE_URL}/releases）`);
  if (DRY_RUN) {
    log('=== dry-run 结束：以上为发布计划，未执行任何推送 ===');
    return;
  }

  // ---- 5. 推送 master ----
  log(`推送 master 到 ${githubRemote} ...`);
  git(`push ${githubRemote} master`, { inherit: true });

  // ---- 6. 创建并推送 tag ----
  if (localTagExists) {
    if (FORCE) {
      git(`tag -f -a ${tag} -m ${JSON.stringify(notes)}`);
      log(`已强制重建标签 ${tag}（指向 ${git('rev-parse --short HEAD')}）`);
    } else {
      log(`标签 ${tag} 已存在且指向当前提交，跳过创建`);
    }
  } else {
    git(`tag -a ${tag} -m ${JSON.stringify(notes)}`);
    log(`已创建标签 ${tag}`);
  }
  git(`push ${FORCE ? '--force ' : ''}${githubRemote} refs/tags/${tag}`, { inherit: true });
  log(`已推送标签 ${tag} 到 ${githubRemote}`);

  log('🎉 本地步骤完成，后续由 GitHub Actions 自动执行：');
  log(`  - 运行状态：${GITHUB_URL}/actions`);
  log(`  - GitHub Release：${GITHUB_URL}/releases/tag/${tag}`);
  log(`  - Gitee Release（同步完成后）：${GITEE_URL}/releases/tag/${tag}`);
  log('  提示：可用 gh run list -R flyxjin/doctor-tauri -L 5 查看流水线进度');
}

try {
  main();
} catch (e) {
  die(e.message);
}
