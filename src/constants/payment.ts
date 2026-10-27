// 收款方式定义：后端白名单（commands.rs PAYMENT_METHODS）与前端展示的单一来源

export const PAYMENT_METHODS = [
  { value: 'cash', label: '现金' },
  { value: 'wechat', label: '微信' },
  { value: 'alipay', label: '支付宝' },
  { value: 'transfer', label: '转账' },
  { value: 'other', label: '其他' },
] as const;

/** 方式值 → 中文标签（未知值原样返回，空值显示 —） */
export function paymentLabel(method?: string | null): string {
  if (!method) return '—';
  return PAYMENT_METHODS.find((x) => x.value === method)?.label ?? method;
}
