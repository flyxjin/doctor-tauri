// 演示模式 mock 契约测试（node 环境，读源码做静态契约校验）
//
// mock 与 Rust 后端是业务逻辑双实现（演示模式在浏览器内模拟 invoke），
// 无法跨语言做行为级对账；但"命令覆盖面"可以机械兜底：
// api/tauri.ts 里每个 invoke 的命令名，mock 必须有同名 handler，
// 否则演示模式（npm run dev + 浏览器）会在该功能上直接抛"未知命令"。
import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { MOCK_COMMAND_NAMES } from '@/mocks/tauriMock';

const apiSource = readFileSync(
  fileURLToPath(new URL('../api/tauri.ts', import.meta.url)),
  'utf-8',
);

// 泛型形态 invoke<T>('cmd') 与非泛型形态 invoke('cmd')（Channel 参数场景）
const generic = [...apiSource.matchAll(/invoke<[^>]*>\(\s*'([a-z_]+)'/g)].map((m) => m[1]);
const plain = [...apiSource.matchAll(/[^.<>]invoke\(\s*'([a-z_]+)'/g)].map((m) => m[1]);
const allCommands = [...new Set([...generic, ...plain])];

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
});
