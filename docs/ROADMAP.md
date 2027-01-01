# Tauri 版路线图（当前 V1.24.2）

> 本文档描述 Tauri 版从 v1.0.0 起的后续迭代计划。
> Python 版已进入维护模式，所有新功能只在 Tauri 版实现。

---

## 当前状态（V1.24.0 @ 2026-12-18）

### 已完成

- ✅ 488 味中药材种子数据（300 + 19 + 81 + 88 四批迁移）
- ✅ 169 张经典方剂模板（JSON 类型守卫校验）
- ✅ 十八反十九畏配伍禁忌预警（41 对规则，包含策略匹配）
- ✅ 患者过敏史冲突检测（双模式：药材名直接命中 + 禁忌字段提及）
- ✅ 批次 + 效期管理 + FEFO 跨批次出库
- ✅ 处方删除按批次精确回扣库存
- ✅ 销售趋势纯 SVG 折线图（零依赖）
- ✅ 数据备份还原 + SHA256 校验
- ✅ Gitee Releases 无感自动更新（启动后台静默下载 + NSIS 静默安装）
- ✅ CSP 策略 + SQL 全参数化 + 路径遍历防护 + 金额服务端重算
- ✅ 231 个测试（前端 117 + 后端 114；以 CI 实际统计为准）
- ✅ 收款登记与日结（实收金额、抹零、按收款时间归日；迁移 016 `payments`）
- ✅ 首次使用向导（诊所信息 / 库存预警天数 / 完成标记）
- ✅ 时区口径统一（业务日期存本地墙上时间，审计时间戳存 UTC，修复 16:00 后错账到次日）
- ✅ 备份还原顺序修复（Windows 下先释放文件句柄再替换数据库，还原前自动备份）
- ✅ 全局快捷键系统（Ctrl+1~9 切页 / Ctrl+S 保存处方 / F1 帮助）
- ✅ 深浅主题切换（localStorage 持久化，重启后保持）
- ✅ SQLite 连接级调优（WAL + temp_store=MEMORY + mmap_size=128MB）
- ✅ 169 张方剂模板（53 + 116 扩充，全部药材与数据库精确匹配）
- ✅ 数据导入导出统一入口（设置页：模板下载 / 批量导入 / 全量导出）
- ✅ NSIS 安装包（currentUser，~3 MB）+ 便携 EXE（~7 MB）
- ✅ 用户操作手册（[docs/用户操作手册.md](用户操作手册.md)，V1.24.0，软著申请材料）
- ✅ GitHub Actions CI（test job）
- ✅ 处方 PDF 导出（v1.1.0，生成处方 HTML 后走系统打印对话框另存 PDF）
- ✅ CI/Release 工作流（tag 触发自动构建 NSIS + 便携 EXE + SHA256 侧车文件）
- ✅ 健壮性增强（v1.2.0）：配伍禁忌双向匹配、Mutex 中毒恢复、总金额服务端重算、统一错误 UI
- ✅ 数据正确性修复（v1.4.0）：删除处方双重回扣回归防护、时区口径统一（本地日期）、效期入口校验、回扣量静默丢失兜底
- ✅ 安全加固（v1.4.0）：更新包 SHA256 校验 + 下载源白名单 + 安装程序路径校验、CSV 公式注入防护（前后端）、备份路径 canonicalize 校验
- ✅ 商业功能（v1.4.0）：未保存处方拦截、备份超 7 天提醒、帮助/关于弹窗、操作日志日期筛选、处方历史 500 条上限提示、浏览器演示模式（mock invoke）
- ✅ 深色模式对比度修复与硬编码颜色清理（WCAG AA）
- ✅ 自动备份：每 6 小时检查一次，当天无任何备份（手动或自动）时自动创建 `medicine_system_auto_*`，
  失败在界面提示；仅自动备份参与保留策略（保留最近 14 份），手动备份永不清理；备份核心逻辑提取至 [backup.rs](../src-tauri/src/backup.rs) 供命令与启动共用
- ✅ Excel (.xlsx) 批量导入：read-excel-file 解析首个工作表，与 CSV 共用行转换
  （recordsFromRows），导入页支持 .csv/.xlsx 双格式
- ✅ CI 代码签名预留：release.yml 内置可选签名步骤（Secrets 配置 WINDOWS_CERT_PFX/
  WINDOWS_CERT_PWD 即自动对安装包与便携 EXE 签名，未配置自动跳过）

### 待完成（按优先级）

---

## P0 — 商用门槛（必须）

### 1. 代码签名证书

- **Issue**: [IK3Y7P](https://gitee.com/flyxjin/doctor/issues/IK3Y7P)
- **目标**: 消除 Windows SmartScreen「未知发布者」警告
- **状态**: CI 签名步骤已预留（release.yml），购证后配置 `WINDOWS_CERT_PFX` /
  `WINDOWS_CERT_PWD` 两个 Secret 即自动启用
- **方案**:
  - 购买 OV 证书（~¥1500/年）或 EV 证书（~¥3500/年），导出 .pfx 转 base64 存入 GitHub Secrets
  - release.yml 自动执行 `signtool sign /fd SHA256 /tr <时间戳服务器>`（本仓库已内置）
- **验收**: 安装时无 SmartScreen 警告，文件属性显示发布者

### 2. PDF 处方导出 ✅（已完成，v1.1.0）

- **实现**: 后端生成处方 HTML，前端 `exportHtmlAsPdf` 走系统打印对话框（Microsoft Print to PDF）另存为 PDF
- **验收**: 处方历史页「导出PDF」按钮可用

### 3. GitHub Actions Release 工作流 ✅（已完成，v1.1.0）

- **实现**: `.github/workflows/release.yml`（tag 触发构建 NSIS + 便携 EXE + SHA256 侧车并创建 GitHub Release，同步 Gitee Release）；`sync-gitee.yml` 在 CI 通过后同步 master 与 v* 标签到 Gitee；ci.yml 覆盖 tsc/eslint/vitest/cargo test/clippy/fmt（2026-09 修复过路径指向错误）
- **验收**: 推送 `v*` tag 自动触发构建

---

## P1 — 体验增强（推荐）

### 4. 全局快捷键系统 ✅（已完成）

- **目标**: 支持常用快捷键（Ctrl+S 保存 / Ctrl+1~9 切换页面 / F1 帮助）
- **实现**: React window keydown 监听（MainLayout + Prescription 页），无需额外插件
- **验收**: F1 显示快捷键说明 Modal，Ctrl+1~9 切页、Ctrl+S 保存处方均可用

### 5. Excel (.xlsx) 批量导入 ✅（已完成）

- **目标**: 除 CSV 外支持 Excel 格式批量导入
- **实现**: 前端 `read-excel-file` 解析首个工作表（动态 import 按需加载），与 CSV 共用
  `recordsFromRows` 行转换；导入页 accept `.csv/.xlsx`
- **验收**: 批量导入页选择 .xlsx 文件即可预览并导入

### 6. 帮助 / 快捷键说明对话框 ✅（已完成）

- **目标**: 应用内随时查看快捷键清单
- **实现**: Ant Design Modal + 快捷键表，F1 全局触发
- **验收**: F1 弹出快捷键说明

### 7. 集成测试 / E2E 测试

- **目标**: 覆盖核心业务流（开方→扣库存→删除→回扣）
- **方案**: Playwright + Tauri WebDriver
- **验收**: CI 跑 E2E 测试通过

---

## P2 — 锦上添花（可选）

### 8. 更多方剂模板 ✅（已完成）

- **目标**: 扩充至 50+ 张方剂模板
- **实现**: `src/data/prescription_templates.json` 扩充至 169 张，覆盖《方剂学》主要分类，全部药材经脚本校验与 488 味数据库匹配
- **验收**: 模板选择对话框按分类展示，支持搜索

### 9. 数据库迁移工具

- **目标**: 支持数据库 schema 版本管理与回滚
- **方案**: 引入 `refinery` crate 或保持现有 `schema_migrations` 表 + 增加回滚支持
- **验收**: 可查看迁移历史，可回滚最近一次迁移

### 10. 主题切换 ✅（已完成）

- **目标**: 支持浅色/深色主题切换
- **实现**: Ant Design ConfigProvider + `theme.darkAlgorithm`，配合 CSS 变量覆盖，localStorage 持久化
- **验收**: 顶栏灯泡按钮切换主题，重启后保持

### 11. 多语言支持

- **目标**: 支持简体中文 / 繁体中文 / 英文
- **方案**: `react-i18next` + 语言资源文件
- **验收**: 设置页可切换语言，所有文案翻译

### 12. 数据导入导出向导 ✅（已完成，精简版）

- **目标**: 统一的数据导入导出界面，支持药材 / 处方 / 患者多类型
- **实现**: 设置页「数据导入导出」卡片：前往批量导入 / 下载导入模板 / 导出全量药材 CSV；处方与患者导出保留在各自页面
- **验收**: 设置页有「数据迁移」入口，打通模板下载→批量导入→全量导出闭环

---

## 技术债与升级轨道（v1.16.0 盘点）

### 已清理（v1.16.0）

- ✅ **commands.rs 单体拆分** — 5400+ 行按业务域拆为 `commands/` 目录（medicine / inventory /
  prescription / patient / settings / payment / stats / import_export / logs / backup + 共享
  mod.rs + 独立 tests.rs），机械搬移不改函数体；lib.rs 注册改为域全路径（tauri 命令宏按定义模块解析）
- ✅ **迁移注册防漏** — 新增测试校验 `migrations/` 目录文件与 `MIGRATIONS` 数组一一对应且顺序一致，
  新增迁移忘注册从"静默不生效"变为"测试失败"
- ✅ **日结边界统一** — 收款日结从 `<= '23:59:59'` 闭区间改为与其他时间筛选一致的半开区间
  `[当日 00:00, 次日 00:00)`，23:59:59.5 的收款不再漏进次日
- ✅ **缓存失效集中化** — 新增 [cacheInvalidation.ts](../src/utils/cacheInvalidation.ts)，
  按业务域（处方/库存/收款）集中失效，替换各页手写清单（`['prescriptions']` 匹配不到
  `['patient-prescriptions']` 的坑已实际踩过两次）
- ✅ **演示模式契约测试** — 校验 api/tauri.ts 每个命令都有 mock 实现（及反向无遗留），
  mock 与后端双实现的"覆盖面漂移"由测试兜底
- ✅ **金额 f64 → 整数分**（v1.18.0）— 迁移 018 重建 6 张表 8 个金额列为 INTEGER 分
  （`ROUND(x * 100)`，`inventory_history` 保留 NULL 语义）；Rust/前端类型、IPC、统计与
  打印全链路改为 `*_cents`；只在边界做元↔分转换，迁移前自动备份、失败保留
- ✅ **命令薄壳化（高风险域）+ 模拟测试清零**（v1.19.0）— update_stock / adjust_stock /
  list_inventory_history / list_operation_logs / list_expiring_batches / get_dashboard_data /
  batch_import_medicines / list_prescriptions 拆出 `*_impl(&Connection)` 可测核心（薄壳只留
  参数解包 + state.lock()）；tests.rs 18 处"复写 SQL 模拟"全部改为直调真身——其中 2 处
  模拟 SQL 已与生产漂移（低库存聚合分组键、效期窗口缺 'localtime'），转换后顺带修正，
  update_stock 的 FEFO 出库路径首次获得端到端真身覆盖。前端顺带修复：侧栏菜单接入
  未保存拦截（与 Ctrl+1~9 共用 navigateWithGuard，原 `<Link>` 直连会静默丢处方）；
  开方页收款失效统一走 invalidatePaymentData（修复漏失效患者消费统计）；
  开方页库存兜底 fetchQuery 补 queryFn（原兜底路径必抛 Missing queryFn）。
  其余命令薄壳化继续按域推进（medicine/patient/settings 等低风险读命令随后续轮次补齐）
- ✅ **库存账本模块 stock_ledger**（v1.20.0）— `inventory_history` 流水 INSERT 的 8 份
  字面量拷贝（处方 ×3 / 库存 ×3 / 导入 ×2）收敛为 `record_stock_change` 唯一入口；
  开方扣减与出库两处手写 FEFO 循环收敛为 `deduct_stock_fefo` 唯一应用入口
  （不足报缺口不部分扣减、逐批流水必写的不变量归账本所有）；`select_batches_fefo` /
  `BatchDeduction` 自 inventory.rs 原样迁入；处方删除的回扣 helper 留在 prescription.rs
  （属删除处方的业务语义），仅共享流水写入。新增防漏守卫测试
  `test_history_insert_is_centralized`（复贴流水 INSERT 直接触发测试失败，测试 fixture
  形态不同不受影响）。
- ✅ **查询键工厂 queryKeys.ts**（v1.21.0）— 12 个文件 30 处内联 queryKey 字面量收敛为
  按域键工厂（域根 all + 派生构造器，构造器产物必须是域根的延长）；页面 useQuery /
  fetchQuery 与 cacheInvalidation 域函数的键源统一取自工厂，形状由 golden 测试钉死；
  cacheInvalidation 新增第四域函数 invalidateMedicineData；BatchImport 手写失效清单
  改走集中失效（顺带修复漏失效的 inventory-history——导入写入的流水此前不会刷新
  库存历史抽屉）。
- ✅ **IPC 三方对账 + mock 行为对齐**（v1.22.0）— 契约测试升级为三方：lib.rs
  `generate_handler!`（57 命令）为唯一事实，前端包装（54）与 mock 实现都不得超出
  注册面，3 个孤儿命令（get_medicine/get_patient/get_patient_prescriptions）白名单
  附理由登记；mock 行为对齐后端语义——create_prescription 补帖数乘法（此前不乘
  dosage_count）、服务端金额重算、库存不足整单拦截（此前允许负库存）、删除按扣减
  明细精确回扣（此前只回单批次，跨批扣减会漏回）、get_patient_statistics 收 id、
  配伍表 8 对子集 → 51 对全量 + 双向包含匹配；新增行为测试
  tauriMock.behavior.test.ts 钉死语义。演示模式从"假设准确"变为"测试保证"。
- ✅ **收款组件化 + 时间口径 helper**（v1.23.0，2026-11-28 评审 6 候选全部收官）—
  PaymentModal 组件收敛开方页/历史页两份逐字节相同的收款表单（风险最高的钱 UI
  此前零页面级覆盖，现组件测试钉住校验/预填/提交）；MoneyInput 组件收口 4 处
  内联元↔分换算，parseYuanToCents 从零调用变为边界唯一入口且与 Rust 同语义
  （拒负收 +）；后端 push_audit_day_range 收敛 2 处逐字复制的 UTC 半开区间过滤
  （v1.13.0 错账事故的口径约定进代码）。剩余技术债仅：命令薄壳化余量
   （medicine/patient/settings 低风险读命令）、前端大版本升级轨道、挂起项两项
- ✅ **V1.24.0（2026-12-18）软著定稿对齐** — 配伍禁忌 / 过敏由"仅提示"改为强制二次复核确认
   （后端兜底 + 审计日志）；删除处方作废关联收款并保留作废记录（不物理删除）；自动备份改为每 6 小时检查、
   当天无备份则创建并在失败时界面提示；批量导入默认遇错整体回滚、重复导入按批次键去重不累加库存；
   版本号四面统一 V1.24.0，申请指南 / 手册 / README 补齐 PIPL 提示与著作权人署名说明

### 挂起项（按既定结论延后，勿遗忘）

1. **患者/库存服务端分页** — 目前"整库拉取 + 前端过滤"，488 药材无压力；患者档案增长到
   数千条后再做（届时 History 页 500 条上限一并重审）。
2. **演示 mock 与 Rust 的行为级对账** — 覆盖面已由契约测试兜底，FEFO/日结等业务行为
   双实现的一致性仍靠人工；若演示模式重要性上升，可考虑降级为"静态数据展示"级 mock。

### 前端大版本升级轨道（一次性专项，勿与功能混版）

| 升级 | 收益 | 主要工作量 |
|------|------|-----------|
| **antd 5 → 6**（含 @ant-design/icons 6） | 移除 `@ant-design/v5-patch-for-react-19`、获得 React 19 原生支持与新 token 体系 | 9 页 + 组件适配、`imageStyle` 等废弃 API 清理、主题双轨 CSS 重审 |
| react-router-dom 6 → 7 | 保持路由生态不过时 | API 变化评估（相对小） |
| vite 7 → 8 / eslint 9 → 10 / typescript 6 → 7 / @types/node 20 → 26 | 工具链保鲜 | 各自 breaking changes 逐一过 |

> 原则：小版本随时跟（v1.16.0 已全部升到 semver 上限），大版本一次一个专项 + 全量回归，
> 不与功能版本混发。

---

## 版本规划

| 版本 | 目标 | 关键交付 |
|------|------|---------|
| **v1.0.0** | 里程碑发布 | 功能完成度达标，Python 版转维护模式，用户操作手册 |
| **v1.1.0** | 商用门槛 | 代码签名证书 + PDF 导出 + CI Release 工作流 |
| **v1.2.0** | 体验增强 | 全局快捷键 + Excel 导入 + 帮助对话框 + E2E 测试 |
| **v1.3.0** | 功能扩展 | 更多方剂模板（53 张）+ 主题切换 + 快捷键 + 数据导入导出入口 |
| **v1.4.0** | 数据正确性 + 安全加固 | 双重回扣修复 + 时区口径统一 + 更新包 SHA256 校验链路 + 未保存拦截/备份提醒/演示模式 |
| **v2.0.0** | 国际化 | 多语言支持 + 数据迁移向导 |

---

## 软件著作权申请计划

### 申请策略：两版分别申请两个软著（最大化保护范围）

| 申请项 | 软件名称 | 版本 | 源代码提交 | 状态 |
|--------|---------|------|----------|------|
| 软著 1 | 中药材销售管理系统 V5.2.0 | Python 版 | Python 20,609 行 | 材料就绪 |
| 软著 2 | 中药材销售管理系统 V1.24.0 | Tauri 版 | 以 `copyright-output/line-count.txt` 重新生成结果为准（代码定稿后执行 `npm run copyright`） | **材料定稿（2026-12-18，V1.24.0）**：鉴别材料脚本 + 用户手册 + 申请指南齐备，见 [软著申请指南](软著申请指南.md) |

### 申请材料清单

- [x] 源代码（前 30 页 + 后 30 页，每页 50 行）
- [x] 用户操作手册（`docs/用户操作手册.md`，V1.24.0；页数以生成结果为准）
- [x] 软件名称规范：「中药材销售管理系统」
- [x] 版本号明确：Python v5.2.0 / Tauri v1.24.0
- [x] 开发完成日期：2026-12-18（V1.24.0 定稿日）
- [x] 首次发表日期：未发表（V1.24.0 尚未公开发布；2026-07-20 的 Gitee Release 属 v0.1.0 等旧版本，详见指南第五节第 2 条）
- [x] 著作权人：个人申请填身份证姓名 / 企业申请填营业执照名称（品牌署名「东方本草」不作为著作权人登记）
- [ ] 申请表（中国版权保护中心表格）
- [ ] 身份证明（身份证/营业执照复印件）

---

## 维护策略

### Tauri 版（主推）

- **接收**: 新功能、Bug 修复、安全补丁、性能优化
- **发布节奏**: 每月 1-2 个 minor 版本，关键 Bug 随时 patch

### Python 版（Legacy）

- **仅接收**: 重大 Bug 修复、安全漏洞补丁
- **不接收**: 新功能、性能优化、UI 改进
- **最终状态**: 维护至 2027-07-28（1 年），之后视用户反馈决定是否归档

### 数据互通

两版数据库 schema 保持对齐，用户可在两版之间迁移数据：
- Tauri 版 Settings → 创建备份
- Python 版 Settings → 还原备份（反之亦然）
- 备份前需关闭另一版本，避免数据库锁

---

## 决策记录

### 为什么选择 Tauri 版作为主推？

1. **功能更完整**: 488 味药材 vs 300 味、169 张模板 vs 22 张、FEFO 出库、过敏检测、SVG 图表
2. **安全更深入**: CSP 策略、SQL 全参数化、路径遍历防护、金额服务端重算、CRUD 全事务原子化
3. **性能更优**: Rust 原生编译启动秒开、WAL 模式、N+1 查询消除、Vite 五分包
4. **工程化更成熟**: 版本号 SSOT 同步脚本、57 个 IPC 命令、12 张业务表、CHANGELOG 持续维护
5. **打包更简洁**: 单文件即开即用，无需首次联网下载 Python 环境

### 为什么不直接废弃 Python 版？

1. **学习价值**: PySide6 + SQLAlchemy 2.0 ORM + PyAppify 是完整的 Python 桌面开发教学案例
2. **软著保护**: 两版代码完全不同，分别申请两个软著可最大化知识产权保护范围
3. **历史兼容**: 已有 Python 版用户可继续使用，数据可迁移到 Tauri 版
4. **维护成本低**: 仅修关键 Bug，不投入新功能开发，维护负担可控

---

**最后更新**: 2026-12-18（V1.24.0 定稿，软著材料对齐）
**品牌署名**: © 2026 东方本草（著作权登记按申请人身份证姓名或营业执照名称填写）
