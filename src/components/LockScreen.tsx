import { useEffect, useRef, useState } from 'react';
import { App, Alert, Button, Input, Modal } from 'antd';
import { LockOutlined } from '@ant-design/icons';
import type { InputRef } from 'antd';
import { getSecurityStatus, recoverSecurityLock, verifySecurityLock } from '@/api/tauri';
import { formatError } from '@/utils/formatError';
import type { SecurityStatus } from '@/types';

interface LockScreenProps {
  /** PIN 校验通过后回调，由外层放行主界面 */
  onUnlock: () => void;
}

/** 启动锁定门禁：启用应用锁后，主界面在 PIN 校验通过前完全不挂载
 *
 * - PIN 输错有次数限制（默认 5 次），超限锁定 5 分钟，状态持久化在后端；
 * - 忘记 PIN 可用启用锁时的 8 位恢复码重置应用锁；
 * - 本组件挡在路由之外，锁定期间任何页面组件与数据查询都不会加载。
 */
export default function LockScreen({ onUnlock }: LockScreenProps) {
  const { message } = App.useApp();
  const [pin, setPin] = useState('');
  const [busy, setBusy] = useState(false);
  const [remaining, setRemaining] = useState(0);
  const [recoverOpen, setRecoverOpen] = useState(false);
  const [recoverCode, setRecoverCode] = useState('');
  const [recovering, setRecovering] = useState(false);
  const inputRef = useRef<InputRef>(null);

  // 初始状态：后端处于锁定保护中则直接进入倒计时
  useEffect(() => {
    getSecurityStatus()
      .then((s: SecurityStatus) => setRemaining(Math.max(0, s.locked_seconds)))
      .catch(() => setRemaining(0));
  }, []);

  // 锁定倒计时
  useEffect(() => {
    if (remaining <= 0) return;
    const timer = setInterval(() => setRemaining((r) => (r > 0 ? r - 1 : 0)), 1000);
    return () => clearInterval(timer);
  }, [remaining > 0]); // eslint-disable-line react-hooks/exhaustive-deps

  const submit = async () => {
    if (!pin || busy || remaining > 0) return;
    setBusy(true);
    try {
      const result = await verifySecurityLock(pin);
      if (result.unlocked) {
        onUnlock();
        return;
      }
      setPin('');
      message.error(result.message);
      setRemaining(Math.max(0, result.locked_seconds));
    } catch (e) {
      message.error(formatError(e));
    } finally {
      setBusy(false);
    }
  };

  const submitRecovery = async () => {
    if (!recoverCode || recovering) return;
    setRecovering(true);
    try {
      await recoverSecurityLock(recoverCode);
      setRecoverOpen(false);
      setRecoverCode('');
      message.success('应用锁已重置，请重新进入后在「系统设置」设置新的 PIN');
      onUnlock();
    } catch (e) {
      // 恢复码错误的提示由后端返回（含剩余次数/锁定秒数），同 PIN 口径
      message.error(formatError(e));
      setRecoverCode('');
    } finally {
      setRecovering(false);
    }
  };

  return (
    <div
      style={{
        position: 'fixed',
        inset: 0,
        zIndex: 10000,
        background: 'var(--bg-color)',
        display: 'flex',
        flexDirection: 'column',
        alignItems: 'center',
        justifyContent: 'center',
      }}
    >
      <div
        style={{
          width: 360,
          background: 'var(--bg-surface)',
          border: '1px solid var(--border-light)',
          borderRadius: 'var(--radius-lg)',
          boxShadow: 'var(--shadow-lg)',
          padding: '36px 32px',
          textAlign: 'center',
        }}
      >
        <div
          className="tcm-logo-icon"
          style={{ width: 56, height: 56, fontSize: 28, margin: '0 auto 16px' }}
        >
          本
        </div>
        <div style={{ fontSize: 17, fontWeight: 600, fontFamily: 'var(--font-display)' }}>
          中药材销售管理系统
        </div>
        <div style={{ fontSize: 13, color: 'var(--text-muted)', margin: '6px 0 24px' }}>
          应用已锁定，请输入 PIN 码解锁
        </div>

        {remaining > 0 ? (
          <Alert
            type="warning"
            showIcon
            message="错误次数过多，已临时锁定"
            description={`${remaining} 秒后可再次尝试。`}
          />
        ) : (
          <Input.Password
            ref={inputRef}
            autoFocus
            size="large"
            placeholder="PIN 码（4~12 位数字）"
            value={pin}
            maxLength={12}
            inputMode="numeric"
            onChange={(e) => setPin(e.target.value.replace(/\D/g, ''))}
            onPressEnter={() => void submit()}
            suffix={
              <Button
                type="primary"
                size="small"
                icon={<LockOutlined />}
                loading={busy}
                onClick={() => void submit()}
              >
                解锁
              </Button>
            }
          />
        )}

        <Button
          type="link"
          size="small"
          style={{ marginTop: 16 }}
          onClick={() => setRecoverOpen(true)}
        >
          忘记 PIN 码？
        </Button>
        <div style={{ fontSize: 12, color: 'var(--text-muted)' }}>
          忘记 PIN 时，可使用设置应用锁时保存的 8 位恢复码重置。
        </div>
      </div>

      <Modal
        title="通过恢复码重置应用锁"
        open={recoverOpen}
        onCancel={() => setRecoverOpen(false)}
        okText="重置应用锁"
        cancelText="取消"
        confirmLoading={recovering}
        okButtonProps={{ disabled: !recoverCode }}
        onOk={() => void submitRecovery()}
        width={440}
      >
        <p style={{ color: 'var(--text-secondary)' }}>
          输入启用应用锁时保存的 8 位恢复码。校验通过后应用锁将被重置（PIN 清除），
          重新进入应用后请在「系统设置」重新设置 PIN。
        </p>
        <p style={{ color: 'var(--text-secondary)', fontSize: 12 }}>
          提示：恢复码错误同样计入错误次数，连续错误会触发临时锁定。
        </p>
        <Input
          placeholder="8 位恢复码"
          value={recoverCode}
          maxLength={8}
          inputMode="numeric"
          onChange={(e) => setRecoverCode(e.target.value.replace(/\D/g, ''))}
          onPressEnter={() => void submitRecovery()}
        />
      </Modal>
    </div>
  );
}
