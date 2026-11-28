// 金额整数分工具（1 元 = 100 分）
//
// P0：只提供类型与边界转换，页面行为不变。P1 起数据库与 IPC 统一使用整数分，
// 业务计算全程在分上进行，只有 CSV 导入导出与表单输入等边界才做「元 ↔ 分」转换。

/** 金额的整数分表示（1 元 = 100 分） */
export type Cents = number;

/**
 * 分 → 展示字符串（固定两位小数，不含货币符号与千分位）。
 *
 * 全程整数运算，避免 `cents / 100` 的二进制浮点误差。
 * @example formatCents(1234) === '12.34'
 */
export function formatCents(cents: Cents): string {
  const value = Math.trunc(cents);
  const sign = value < 0 ? '-' : '';
  const abs = Math.abs(value);
  return `${sign}${Math.floor(abs / 100)}.${String(abs % 100).padStart(2, '0')}`;
}

/**
 * 元（字符串或数字）→ 分；非法输入返回 null。
 *
 * 只接受最多两位小数的十进制写法（如 "12.34"、"12.3"、"12"），
 * 不接受科学计数法、千分位、超过两位的小数或空串。
 * 供 CSV 导入与表单输入等边界使用；业务计算不要在元上做浮点运算。
 * @example parseYuanToCents('12.34') === 1234
 */
export function parseYuanToCents(value: string | number): Cents | null {
  const text = (typeof value === 'number' ? String(value) : value).trim();
  // String.prototype.match（语义同 RegExp exec；此处非子进程调用）
  const matched = text.match(/^\+?(\d+)(?:\.(\d{1,2}))?$/);
  if (!matched) return null;
  const [, intPart, fracPart = ''] = matched;
  const cents = Number(intPart) * 100 + Number(fracPart.padEnd(2, '0') || '0');
  return Number.isSafeInteger(cents) ? cents : null;
}

/**
 * 元（数字）→ 分，四舍五入到整分（半值远离零）。
 *
 * 与后端 yuan_to_cents 工具同语义，仅用于表单输入边界；
 * 业务计算全程使用整数分，不要在元上做浮点运算。
 */
export function yuanToCents(yuan: number): Cents {
  return Math.round(yuan * 100);
}
