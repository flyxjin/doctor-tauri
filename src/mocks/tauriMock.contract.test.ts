// 演示模式 mock 契约测试（node 环境，读源码做静态契约校验）
//
// mock 与 Rust 后端是业务逻辑双实现（演示模式在浏览器内模拟 invoke），
// 无法跨语言做行为级对账；但"命令覆盖面"可以机械兜底：
// 1. api/tauri.ts 里每个 invoke 的命令名，mock 必须有同名 handler，
//    否则演示模式（npm run dev + 浏览器）会在该功能上直接抛"未知命令"；
// 2. 三方对账（v1.22.0）：lib.rs generate_handler! 注册清单为唯一事实——
//    前端包装与 mock 实现都不应超出后端注册面（超出的 invoke 在 Tauri 窗口
//    会运行时报"命令不存在"，vitest/演示模式均测不出）；
//    后端超出前端的部分须在 ORPHAN_COMMANDS 显式白名单（防止新命令被静默遗忘）。
import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { MOCK_COMMAND_NAMES } from '@/mocks/tauriMock';

const apiSource = readFileSync(
  fileURLToPath(new URL('../api/tauri.ts', import.meta.url)),
  'utf-8',
);
const libSource = readFileSync(
  fileURLToPath(new URL('../../src-tauri/src/lib.rs', import.meta.url)),
  'utf-8',
);

// 泛型形态 invoke<T>('cmd') 与非泛型形态 invoke('cmd')（Channel 参数场景）
const generic = [...apiSource.matchAll(/invoke<[^>]*>\(\s*'([a-z_]+)'/g)].map((m) => m[1]);
const plain = [...apiSource.matchAll(/[^.<>]invoke\(\s*'([a-z_]+)'/g)].map((m) => m[1]);
const allCommands = [...new Set([...generic, ...plain])];

// lib.rs generate_handler! 注册清单：commands::domain::cmd 与 security::/updater:: 两种路径
const handlerBlock = libSource.slice(
  libSource.indexOf('generate_handler!['),
  libSource.indexOf('])'),
);
const backendCommands = [
  ...new Set(
    [...handlerBlock.matchAll(/(?:commands::[a-z_]+|(?:security|updater))::([a-z_]+)/g)].map(
      (m) => m[1],
    ),
  ),
];

/**
 * 后端已注册但前端未包装的命令白名单（附理由，防新孤儿静默溜入）。
 * 这三个是单查命令：患者抽屉与处方列表复用 list_prescriptions / 列表接口，
 * 单条查询能力保留在 IPC 面上供未来使用，无需包装。
 */
const ORPHAN_COMMANDS = ['get_medicine', 'get_patient', 'get_patient_prescriptions'];

describe('演示模式 mock 契约', () => {
  it('api/tauri.ts 的每个 invoke 命令都必须有 mock 实现', () => {
    expect(allCommands.length).toBeGreaterThan(40);
    const missing = allCommands.filter((c) => !MOCK_COMMAND_NAMES.includes(c));
    expect(
      missing,
      `以下命令在 src/mocks/tauriMock.ts 缺少实现，演示模式会报未知命令：${missing.join(', ')}`,
    ).toEqual([]);
  });

  it('mock 不应包含 api/tauri.ts 已不再调用的遗留命令', () => {
    // 清理 api 侧命令时容易忘了删 mock；出现 drift 时提醒同步
    const stale = MOCK_COMMAND_NAMES.filter((c) => !allCommands.includes(c));
    expect(stale, `以下 mock 命令已无前端调用方，请确认是否删除：${stale.join(', ')}`).toEqual(
      [],
    );
  });

  it('lib.rs 注册清单应能被解析（三方对账的前提，防正则静默失效）', () => {
    expect(
      backendCommands.length,
      'generate_handler! 解析结果异常，请检查注册块或提取正则',
    ).toBeGreaterThanOrEqual(50);
  });

  it('前端包装的每个命令都必须在 lib.rs 注册（超面 invoke 在 Tauri 窗口运行时才炸）', () => {
    const unregistered = allCommands.filter((c) => !backendCommands.includes(c));
    expect(
      unregistered,
      `以下命令前端 invoke 了但后端未注册：${unregistered.join(', ')}`,
    ).toEqual([]);
  });

  it('mock 实现同样不得超出后端注册面', () => {
    const unregistered = MOCK_COMMAND_NAMES.filter((c) => !backendCommands.includes(c));
    expect(unregistered, `以下 mock 命令后端未注册：${unregistered.join(', ')}`).toEqual([]);
  });

  it('后端孤儿命令必须显式白名单（新增未包装命令时更新本清单并附理由）', () => {
    const orphans = backendCommands.filter((c) => !allCommands.includes(c));
    // 白名单本身也必须仍然准确：不再注册的或已被包装的要移出
    const staleOrphans = ORPHAN_COMMANDS.filter(
      (c) => allCommands.includes(c) || !backendCommands.includes(c),
    );
    expect(
      staleOrphans,
      `ORPHAN_COMMANDS 白名单已过期（命令已被包装或后端已移除）：${staleOrphans.join(', ')}`,
    ).toEqual([]);
    const unknown = orphans.filter((c) => !ORPHAN_COMMANDS.includes(c));
    expect(
      unknown,
      `发现新的未包装命令，请在 ORPHAN_COMMANDS 白名单登记并附理由：${unknown.join(', ')}`,
    ).toEqual([]);
  });
});
