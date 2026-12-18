// 金额输入组件（value 以整数分为单位）——「元 ↔ 分」输入边界的唯一换算点（v1.23.0）
//
// 此前 4 处页面各自内联 value={cents/100} + onChange Math.round(v*100)，
// money.ts 的解析工具反而零调用。收口后：显示侧走本组件与 formatCents，
// 输入侧经 yuanToCents 一次取整；页面业务代码不再出现裸的 *100 / /100。
import { InputNumber } from 'antd';
import { yuanToCents } from '@/utils/money';

interface MoneyInputProps {
  /** 受控值：整数分（null = 未填写） */
  cents: number | null;
  /** 清空输入时回调 null（需要"清空即 0"语义的场景在调用方 `c ?? 0`） */
  onChangeCents: (cents: number | null) => void;
  /** 元单位下限（缺省 0.01 元；行内编辑单价等场景可传 0） */
  minYuan?: number;
  /** 元单位上限（缺省 100 万元，与后端价格校验上限一致） */
  maxYuan?: number;
  /** 步进（缺省 0.01 元） */
  step?: number;
  /** 尺寸透传（表格行内编辑用 small） */
  size?: 'small' | 'middle' | 'large';
  /** 后缀；表格行内编辑传 null 隐藏 */
  addonAfter?: string | null;
  /** 宽度（缺省 100%；行内编辑传数字） */
  width?: number | string;
  /** 失焦回调（行内编辑"失焦提交"场景用） */
  onBlur?: () => void;
  /** 回车回调（弹窗表单"回车即提交"场景用） */
  onPressEnter?: () => void;
  disabled?: boolean;
}

export default function MoneyInput({
  cents,
  onChangeCents,
  minYuan = 0.01,
  maxYuan = 1_000_000,
  step = 0.01,
  size,
  addonAfter = '元' as string | null,
  width = '100%',
  onBlur,
  onPressEnter,
  disabled,
}: MoneyInputProps) {
  return (
    <InputNumber
      min={minYuan}
      max={maxYuan}
      step={step}
      precision={2}
      size={size}
      value={cents == null ? null : cents / 100}
      onChange={(v) => onChangeCents(v == null ? null : yuanToCents(Number(v)))}
      style={{ width }}
      addonAfter={addonAfter ?? undefined}
      onBlur={onBlur}
      onPressEnter={onPressEnter}
      disabled={disabled}
    />
  );
}
