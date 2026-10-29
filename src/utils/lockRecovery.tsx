import { Typography } from 'antd';

const { Paragraph, Text } = Typography;

/** modal 实例类型（来自 App.useApp()，避免直接依赖 antd 静态方法） */
type ModalApi = ReturnType<typeof import('antd').App.useApp>['modal'];

/**
 * 恢复码一次性展示弹窗（启用应用锁后调用）。
 *
 * 恢复码是忘记 PIN 时的唯一应用内重置入口，明文只在生成时展示这一次，
 * 因此用强提醒的确认弹窗要求用户保存后再继续。
 */
export function showRecoveryCodeModal(modal: ModalApi, code: string): void {
  modal.success({
    title: '应用锁已启用',
    width: 540,
    okText: '我已保存恢复码',
    content: (
      <div>
        <Paragraph>
          <Text strong style={{ color: '#D97706' }}>
            请立即把下面的 8 位恢复码抄写到安全的地方（仅显示这一次）。
          </Text>
        </Paragraph>
        <Paragraph>
          忘记 PIN 码时，只能凭恢复码在解锁界面重置应用锁；恢复码丢失将无法进入应用
          （只能还原未启用应用锁时期的备份）。
        </Paragraph>
        <Paragraph style={{ textAlign: 'center', margin: '16px 0' }}>
          <Text code copyable={{ text: code }} style={{ fontSize: 28, letterSpacing: 6 }}>
            {code}
          </Text>
        </Paragraph>
      </div>
    ),
  });
}
