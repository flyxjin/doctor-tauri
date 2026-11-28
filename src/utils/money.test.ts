import { describe, it, expect } from 'vitest';
import { formatCents, parseYuanToCents, yuanToCents, type Cents } from './money';

describe('formatCents', () => {
  it('整数分补足两位小数', () => {
    expect(formatCents(0)).toBe('0.00');
    expect(formatCents(5)).toBe('0.05');
    expect(formatCents(50)).toBe('0.50');
    expect(formatCents(100)).toBe('1.00');
    expect(formatCents(1234)).toBe('12.34');
  });

  it('大额不丢精度、不出现科学计数法', () => {
    expect(formatCents(123_456_789)).toBe('1234567.89');
    expect(formatCents(99_999_999_999)).toBe('999999999.99');
  });

  it('负数保留负号', () => {
    expect(formatCents(-5)).toBe('-0.05');
    expect(formatCents(-1234)).toBe('-12.34');
    expect(formatCents(-100)).toBe('-1.00');
  });
});

describe('parseYuanToCents', () => {
  it('字符串金额按两位小数解析', () => {
    expect(parseYuanToCents('12.34')).toBe(1234);
    expect(parseYuanToCents('12.3')).toBe(1230);
    expect(parseYuanToCents('12')).toBe(1200);
    expect(parseYuanToCents('0.05')).toBe(5);
    expect(parseYuanToCents('0')).toBe(0);
    expect(parseYuanToCents(' 8.80 ')).toBe(880);
  });

  it('数字输入同样按字符串语义解析', () => {
    expect(parseYuanToCents(12.3)).toBe(1230);
    expect(parseYuanToCents(0.07)).toBe(7);
    expect(parseYuanToCents(0)).toBe(0);
  });

  it('与后端同语义：拒负数、收前导加号（v1.23.0 对齐）', () => {
    // 负数：金额不存在负值场景，与 Rust parse_yuan_to_cents 一致直接拒绝
    expect(parseYuanToCents('-0.05')).toBeNull();
    expect(parseYuanToCents('-12.34')).toBeNull();
    expect(parseYuanToCents('-0.00')).toBeNull();
    // 前导 + 合法
    expect(parseYuanToCents('+12.34')).toBe(1234);
    expect(parseYuanToCents('+12')).toBe(1200);
  });

  it('非法输入返回 null', () => {
    expect(parseYuanToCents('')).toBeNull();
    expect(parseYuanToCents('   ')).toBeNull();
    expect(parseYuanToCents('abc')).toBeNull();
    expect(parseYuanToCents('12.345')).toBeNull();
    expect(parseYuanToCents(12.345)).toBeNull();
    expect(parseYuanToCents('1e3')).toBeNull();
    expect(parseYuanToCents('1,000')).toBeNull();
    expect(parseYuanToCents('¥12.00')).toBeNull();
    expect(parseYuanToCents('.5')).toBeNull();
    expect(parseYuanToCents('12.')).toBeNull();
  });

  it('yuanToCents：数字边界换算，半值远离零', () => {
    expect(yuanToCents(12.34)).toBe(1234);
    expect(yuanToCents(0)).toBe(0);
    expect(yuanToCents(0.07)).toBe(7);
    expect(yuanToCents(2.5)).toBe(250);
    // 0.1 + 0.2 的二进制误差不应漏到分位
    expect(yuanToCents(0.1 + 0.2)).toBe(30);
  });

  it('与 formatCents 往返一致', () => {
    const samples: Cents[] = [0, 1, 5, 99, 100, 1234, 123_456_789];
    for (const cents of samples) {
      expect(parseYuanToCents(formatCents(cents))).toBe(cents);
    }
  });
});
