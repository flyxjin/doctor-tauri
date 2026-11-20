import { describe, it, expect } from 'vitest';
import { formatCents, parseYuanToCents, type Cents } from './money';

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

  it('负数解析为负分，且不产生 -0', () => {
    expect(parseYuanToCents('-0.05')).toBe(-5);
    expect(parseYuanToCents('-12.34')).toBe(-1234);
    expect(Object.is(parseYuanToCents('-0.00'), 0)).toBe(true);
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

  it('与 formatCents 往返一致', () => {
    const samples: Cents[] = [0, 1, 5, 99, 100, 1234, 123_456_789];
    for (const cents of samples) {
      expect(parseYuanToCents(formatCents(cents))).toBe(cents);
    }
  });
});
