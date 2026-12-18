# 架构总览（ARCHITECTURE）

> 面向维护者的代码地图。读完本文应能在 10 分钟内定位任何功能的实现位置。
> 配套阅读：[README](../README.md)（功能视角）、[软著申请指南](软著申请指南.md)。

## 1. 技术形态

桌面单机应用：**Tauri 2.x**（Rust 后端 + 系统 WebView 前端），数据存本地 SQLite，无服务端。

```
┌───────────── React 前端（WebView） ─────────────┐
│ pages/* ── useQuery/useMutation ── api/tauri.ts │
│                                          │ invoke │
└──────────────────────────────────────────┼────────┘
                                           ▼
┌──────────────── Rust 后端（src-tauri）────────────┐
│ lib.rs: 插件/State 注册 + 启动流程（迁移→自动备份）│
│ commands/: 57 个 #[tauri::command] 按业务域分文件 │
│   （medicine/inventory/prescription/patient/      │
│    settings/payment/stats/import_export/logs/     │
│    backup + stock_ledger 库存账本（流水/FEFO 扣减 │
│    唯一入口）+ mod.rs 共享辅助 + tests.rs）        │
│ security.rs: 应用锁（PIN+恢复码）+ 备份 DPAPI 加密 │
│ db.rs: SQLite 连接（Mutex 串行）+ 版本化迁移       │
│ backup.rs: 备份核心（手动命令与每日自动共用）       │
│ updater.rs: Gitee Release 检查/下载/校验/安装      │
│ compatibility.rs: 十八反十九畏规则（纯数据+匹配）   │
│ models.rs: 与前端 types/index.ts 一一对应的 DTO    │
└──────────────────────────────────────────────────┘
```

## 2. 目录职责速查

| 文件 | 职责 | 备注 |
|------|------|------|
| `src/api/tauri.ts` | **唯一** invoke 封装层，页面不得直接 import `@tauri-apps/api` | 命令名/参数 camelCase |
| `src/main.tsx` | QueryClient 全局配置 + 浏览器演示模式安装 | 演示模式见 §4.8 |
| `src/pages/*` | 9 个页面，antd 组件 + react-query | 单页 300~1100 行 |
| `src/hooks/*` | useCrudMutations（CRUD 失效模板）/ useCsvExport / useCopyToPrescription | 复制 payload 含 `follow_up_days` |
| `src/utils/cacheInvalidation.ts` | **缓存集中失效唯一入口**（处方/库存/收款/主数据四域函数） | 域函数键源取自 queryKeys 工厂 |
| `src/utils/queryKeys.ts` | **查询键唯一工厂**（按域分组：域根 all + 派生构造器） | 页面 useQuery/fetchQuery 与失效前缀都从这里取键；形状由 golden 测试钉死 |
| `src/utils/csv.ts` | CSV 转义/解析（RFC4180 引号内换行）+ 公式注入防护 + Excel 行转换 | 前后端防护对齐 |
| `src/utils/inventory.ts` | 库存聚合与效期状态的**唯一口径**（aggregateInventory/expiryStatus） | |
| `src/utils/settlementPrint.tsx` | 收款日结单 HTML 生成与打印（诊所抬头 + 三栏汇总） | 动态内容 HTML 转义 |
| `src/components/PaymentModal.tsx` | 收款弹窗唯一实现（表单 + 0<实收≤应收校验 + recordPayment + 集中失效） | v1.23.0 收敛，组件测试覆盖 |
| `src/components/MoneyInput.tsx` | 金额输入组件（value 以分计，元↔分换算唯一入口） | v1.23.0 起表单/行内编辑统一使用 |
| `src/mocks/tauriMock.ts` | 浏览器演示模式的内存数据库（拦截 invoke） | 仅 DEV 生效；契约测试兜底覆盖面 |
| `src-tauri/src/lib.rs` | 插件/命令注册（域全路径）+ 启动流程（建库→迁移→每日自动备份） | |
| `src-tauri/src/commands/` | 全部 IPC 命令，按业务域分文件；`mod.rs` 持共享辅助并 re-export，`tests.rs` 跨域单测 | v1.16.0 拆分，新增命令进对应域文件 |
| `src-tauri/src/security.rs` | 应用锁（PBKDF2 PIN + 8 位恢复码 + 锁定状态机）+ 备份 DPAPI 加解密 | 配置存 `app_settings` KV |
| `src-tauri/src/db.rs` | 连接 PRAGMA 调优 + `MIGRATIONS` 数组 + schema_migrations 幂等迁移 | 新迁移在此数组追加（防漏有测试） |
| `src-tauri/src/backup.rs` | 备份核心：checkpoint→复制→SHA256→（DPAPI 加密）→清单；每日自动备份与保留策略 | 手动命令与启动共用 |
| `src-tauri/src/commands/stock_ledger.rs` | 库存账本：`record_stock_change` 流水唯一写入 + `deduct_stock_fefo` FEFO 扣减唯一应用 | v1.20.0 收敛，防漏守卫测试在文件内 |
| `src-tauri/src/updater.rs` | 更新链路：Gitee API → 版本比较 → 下载（URL 白名单）→ SHA256 → 安装（路径校验） | |
| `src-tauri/migrations/*.sql` | 编译期 `include_str!` 嵌入，文件名升序执行 | 命名 `NNN_描述.sql` |

## 3. 关键机制（改动前必读）

### 3.1 批次与 FEFO 出库
- 库存以**批次**为最小单位（`inventory` 表，一药多批）；
- 出库/开方扣减统一走 `stock_ledger::deduct_stock_fefo`（内部 `select_batches_fefo`：`ORDER BY 无效期最后 → expiry_date ASC → created_at ASC`）：逐批扣完自动切下一批，总量不足时报缺口并**不做部分扣减**；
- **库存流水唯一入口**：`stock_ledger::record_stock_change` 是 `inventory_history` 全库唯一 INSERT（入库/出库/调账/导入/处方出库/退库皆经此），防漏守卫测试 `test_history_insert_is_centralized` 拦截复贴（v1.20.0 起此前 8 份字面量拷贝已收敛）；
- 效期/生产日期入库时经 `validate_ymd` 严格校验 `YYYY-MM-DD`——字符串排序直接参与 FEFO，格式不校验会静默错乱。

### 3.2 处方扣减与删除回扣（最易出错的区域）
- 开方时：每个明细行走 `deduct_stock_fefo` 扣减（扣减计划再用于写 pib），并把每批次的扣减量写入关联表 `prescription_item_batches`（pib）；
- 删除处方：`restore_prescription_stock` 统一入口——
  - **新数据**（有 pib 明细）：按明细精确回扣；pib 按（处方，药材）聚合覆盖同名多行，**必须按 medicine_id 去重只回扣一次**（历史 bug，有回归测试）；
  - **老数据**（009 迁移前无明细）：各行独立整量回扣到 fallback 批次（"初始库存"或第一批次）；
  - 所有批次均已删除时懒创建"退库恢复"批次接住回扣量（防静默丢失）。

### 3.3 时间口径约定（易踩坑，v1.13.0 统一）
时间字段分两类，**不可混用**：
- **业务日期** `prescriptions.created_at`：存**本地墙上时间**（前端 DatePicker 传入 `YYYY-MM-DD HH:MM:SS`，后端经 `normalize_local_datetime` 校验并补全；缺省取 `chrono::Local::now()`，不再依赖列默认值）。日结、看板、统计等"某天/某区间"直接 `date(created_at)` 与本地日期比较，**不得再叠加 `'localtime'`/`'utc'` 换算**（历史 bug：写入已是本地时间又转一次，UTC+8 下 16:00 之后的处方被统计到次日）。
- **审计时间戳** `payments.paid_at`、`inventory_history.created_at`、`operation_logs.created_at`、各表 `updated_at`：存 **UTC**（`CURRENT_TIMESTAMP`）。按本地日期筛选时用半开区间 `col >= datetime(?,'utc') AND col < datetime(?,'+1 day','utc')`（同时保住索引）。
- 回归测试：`test_business_date_is_local_wall_clock`、`test_normalize_local_datetime`。
- 例外：`patients` 表建表即用 `datetime('now','localtime')`（历史遗留），新查询勿混用两种口径。

### 3.4 金额口径（v1.18.0 起整数分）
- **存储与传输一律整数分**（`Cents = i64` / TS `Cents = number`）：`inventory.price_cents`、
  `prescription_items.price_cents/amount_cents`、`prescriptions.total_amount_cents`、
  `inventory_history.price_cents/total_amount_cents`、`payments.amount_cents`、
  `prescription_item_batches.price_cents`，IPC 与统计 DTO 同样以 `*_cents` 结尾。
- **计算**：`cents_mul(quantity, price_cents)` 做唯一一次四舍五入；总金额服务端重算，
  不信任前端。统计聚合 `CAST(ROUND(SUM(...)) AS INTEGER)`。
- **边界转换**：CSV 导入导出、表单输入的「元」只在边界用 `yuan_to_cents` /
  `parseYuanToCents` / `formatCents` 转换，业务链路不再出现元单位的浮点运算；
  表单输入统一走 [MoneyInput](../src/components/MoneyInput.tsx) 组件（v1.23.0 起，
  元↔分换算唯一入口，页面不再内联 `*100`/`/100`）；TS 解析规则已与 Rust 同语义
  （拒负数、收前导 +，v1.23.0 对齐）。
- **NULL 语义**：`inventory_history` 的价格/金额允许为 NULL（历史无价记录），迁移与查询
  均保留 NULL，不折算为 0。
- `quantity` / `min_stock` 仍是 `REAL`（克数与阈值，不是金额）。

### 3.4.1 迁移 018 与备份
- `018_money_to_cents.sql` 重建 6 张表、8 个金额列，写入 `ROUND(x * 100)`；重建需要临时
  关闭外键，文件首行标记 `-- @foreign_keys=off`，`run_migrations` 在事务外执行
  `PRAGMA foreign_keys=OFF`，提交前跑 `PRAGMA foreign_key_check`，通过后恢复 `ON`。
- 迁移前自动 `VACUUM INTO` 生成 `pre_migration_018_<时间戳>.db`；失败保留该文件供回滚。
- 迁移不可逆（REAL 元 → INTEGER 分），升级后不能用旧版本打开数据库。

### 3.4.2 浮点残留
- FEFO 余量判定用 `STOCK_EPSILON = 1e-6` 容差，防浮点累加残值误报库存不足（数量仍为 REAL）。

### 3.5 数据库迁移
- 新增迁移：写 `migrations/NNN_描述.sql` → 在 `db.rs` 的 `MIGRATIONS` 数组按序注册（`include_str!` 编译期嵌入）；
  **忘注册会被测试 `test_all_migration_files_are_registered` 拦下**（目录与数组一一对应 + 顺序一致）；
- 幂等：`schema_migrations` 记录已应用版本；每个迁移文件在 `unchecked_transaction` 内执行；恢复旧备份后会自动补跑迁移（`restore_backup` 内）；
- 当前 20 个迁移（001–020，以 `db.rs` 的 `MIGRATIONS` 数组为准）：016 为收款表 `payments`（一处方一条）；019 为价格/过敏安全档案与作废收款、020 为日结固化快照；
  017 为收款作废审计字段（`status`/`voided_at`/`voided_by`/`void_reason`）+ 处方复诊提醒
  `prescriptions.follow_up_days`；018 为金额列 REAL 元 → INTEGER 分（见 §3.4.1）。

### 3.6 备份体系（v1.14.0 起默认加密）
- 手动：`create_backup` 命令；自动：每 6 小时检查一次，当天无备份则创建 `medicine_system_auto_*`，失败在界面提示；
- 仅自动备份参与保留策略（14 份），手动备份永不清理；
- **备份文件默认 DPAPI 加密**（`security.rs::dpapi_protect`，密钥绑定当前 Windows 账户，跨机器无法解密），
  可经 `app_settings: backup_encrypted` 关闭；清单 `.json` 记录 `encrypted` 标记与**明文** SHA256；
- 还原**强制**要求清单存在且含校验值，缺任一拒绝还原（`restore_backup_impl`）；加密备份先解密再按明文 SHA256 校验；
- **还原顺序（v1.13.0 修复）**：`restore_backup` → 还原前自动备份 `medicine_system_pre_restore_<时间戳>` → 解密（如加密）写入 `*.db.restoring` 并校验 → `DbState::replace_with_file`：持锁把旧连接替换为内存库以**真正释放 Windows 文件句柄** → 删 `-wal`/`-shm` → rename 覆盖 → 重开连接 → 补跑迁移。旧实现在连接仍打开时就 rename，Windows 下必报 `os error 5`（回归测试 `test_replace_with_file_while_connection_open`）。

### 3.7 数据安全（security.rs）
- **应用锁**：PIN（4~12 位数字）经 PBKDF2-HMAC-SHA256（16 字节随机盐 + 12 万轮）存 `app_settings`，
  不存明文；连续错 5 次锁定 300 秒，锁定截止时间持久化（重启不可绕过）；
- 8 位恢复码仅启用时明文展示一次（同样只存哈希），是忘记 PIN 的唯一应用内重置入口，
  错误尝试与 PIN 共用计数；`security_setup_lock` 在已启用时会**拒绝裸设置**（改 PIN 必须验旧 PIN）；
- 前端 `SecurityGate`（App.tsx）在 PIN 校验通过前不挂载路由，锁定期间零数据查询（fail-closed）；
- **备份加密**：Windows DPAPI（`CryptProtectData`），加密失败即中止备份（不留明文副本）。

### 3.8 自动更新链路（updater.rs）
`check_for_update`（Gitee API，解析 .exe 资产与 .sha256 侧车）→ `is_newer_version`（语义化分段补齐比较）→ `download_update`（**URL 白名单 gitee.com** + 大小校验 + SHA256 校验）→ `install_update`（**路径必须 canonicalize 在 downloads/ 内**）。三层校验是纵深防御：即使 renderer 被注入也无法借 IPC 拉取/执行任意程序。Release 侧由 `.github/workflows/release.yml` 产出 `.sha256` 侧车并可选签名。

### 3.9 浏览器演示模式
`main.tsx`：`import.meta.env.DEV && !('__TAURI_INTERNALS__' in window)` 时动态加载 `src/mocks/tauriMock.ts`，用内存数据库拦截全部 invoke。Tauri 窗口内永不生效；用于 UI 开发与演示。mock 与后端为双实现，两层测试兜底：
- **契约测试** `tauriMock.contract.test.ts`：①api 每个命令必须有 mock 实现、且无遗留死命令；②**三方对账**（v1.22.0）——lib.rs `generate_handler!` 注册清单为唯一事实，前端包装与 mock 实现都不得超出注册面（超面 invoke 在 Tauri 窗口运行时才炸，vitest 测不出）；后端孤儿命令（get_medicine / get_patient / get_patient_prescriptions，前端复用列表接口）须在 ORPHAN_COMMANDS 白名单附理由登记；
- **行为测试** `tauriMock.behavior.test.ts`：钉住 mock 与后端的关键业务语义一致（开方按单帖×帖数扣减、金额服务端重算、不足不做部分扣减、删除按扣减明细精确回扣、患者统计按 patient_id、配伍双向包含）——mock 的 create_prescription 曾漂移（不乘帖数/允许负库存），v1.22.0 对齐并由测试锁死。

### 3.10 前端缓存键与失效约定
- **键的唯一来源是 `utils/queryKeys.ts` 工厂**（v1.21.0 起）：每个域提供域根 `all`
  与派生构造器（构造器产物必须是域根的延长，TanStack 失效按元素前缀匹配）；
  页面 useQuery/fetchQuery **禁止**内联字面量键，键形状由 `queryKeys.test.ts` golden 钉死；
- 全局**不设** `placeholderData`；仅三个搜索列表页（History/MedicineList/Patients）显式 `keepPreviousData`；
- mutation 后**必须**调用 `utils/cacheInvalidation.ts` 的域失效函数
  （`invalidatePrescriptionData` / `invalidateStockData` / `invalidatePaymentData` / `invalidateMedicineData`），
  **禁止**在页面手写失效清单——`['prescriptions']` 前缀匹配不到 `['patient-prescriptions', …]`
  的坑历史上踩过两次，集中化后新增缓存键只需在 queryKeys.ts 落键 + cacheInvalidation 落域；
- 库存聚合口径唯一来源是 `utils/inventory.ts` 的 `aggregateInventory`，勿在页面重写。

## 4. 测试地图

| 层 | 位置 | 覆盖 |
|----|------|------|
| 后端 | `commands/tests.rs` | FEFO 顺序/跨批回扣/双重回扣回归/删除回退/导入规则/求和校验/URL 白名单/日期校验/本地业务日期/收款校验与作废冲正/复诊提醒口径/CSV 注入/还原强制校验（缺清单/缺校验值/不匹配/明文与加密往返）/迁移注册防漏。测试全部**直接调用 `*_impl(&Connection)` 真身**（v1.19.0 起，不再复写 SQL 模拟；高风险域 update_stock/adjust_stock/list_* /get_dashboard_data/batch_import/list_prescriptions 已薄壳化） |
| 后端 | `commands/mod.rs` | `push_audit_day_range`（UTC 审计时间戳按本地日半开区间过滤的唯一片段，v1.23.0；业务日期禁用，经 list_* 直调测试真身验证） |
| 后端 | `commands/stock_ledger.rs` | 流水 INSERT 集中化防漏守卫（`test_history_insert_is_centralized`，v1.20.0） |
| 后端 | `security.rs` | PIN 哈希往返与规则、锁定状态机、恢复码流程、setup 防绕过、DPAPI 加解密与篡改 |
| 后端 | `backup.rs` / `db.rs` | 备份往返（含加密）、保留策略 / 迁移幂等、外键、还原替换 |
| 后端 | `updater.rs` / `compatibility.rs` | 版本比较与 SHA256 解析 / 十八反十九畏矩阵 |
| 前端 | `src/**/*.test.ts(x)` 共 122 个（V1.24.0 定稿实测） | CSV 往返（引号内换行/注入防护）/ 剂量解析 / 过敏匹配 / 库存聚合 / 模板服务 / 开方保存流程 / 盘点 / **查询键工厂 golden** / **失效域契约** / **演示模式契约（三方对账 + 行为对齐）** |

后端合计 114、前端合计 117（均为当前统计，最终以代码定稿后 CI 实际统计为准）。运行：`npm test`（vitest）、`cargo test --lib`；门禁：CI 同时跑 `tsc` / `eslint` / `cargo clippy -D warnings` / `cargo fmt --check`。

## 5. 代码约定

- 后端错误信息一律中文返回前端；SQL 全参数化；Tauri 命令保持扁平参数（即 IPC 契约，不聚合结构体）；
- 高风险/多行命令拆**薄壳 + `*_impl(&Connection)`**：命令壳只做参数解包与 `state.lock()`，函数体进 impl 供单元测试直调（Tauri 测试无法构造 `State`）。新增命令一律沿用（v1.19.0 起 tests.rs 已全部直调真身，勿再复写 SQL 模拟）；
- 前端组件颜色必须用 CSS 变量（`--text-color` 等），深色模式下硬编码 hex 会不可见；
- 版本号 SSOT 是 `package.json`，改后跑 `npm run version:sync`；
- 提交信息用中文 conventional 风格（feat/fix/chore/docs + 中文摘要）。

## 6. commands.rs 拆分 ✅（已完成，v1.16.0）

原预案（commands.rs 按业务域拆为 commands/ 目录）已于 v1.16.0 执行：机械搬移不改函数体，
`mod.rs` 持共享辅助并以 `pub(crate) use` re-export，lib.rs 以域全路径注册
（tauri 命令宏按定义模块解析）。现行布局见 §1/§2；后续技术债挂起项
（服务端分页、前端大版本升级轨道）统一记录在 [ROADMAP](ROADMAP.md)
「技术债与升级轨道」。

---

*最后更新：2026-12-18（对应 V1.24.0，软著登记版本；后端 114 + 前端 117 测试，以 CI 实际统计为准）*
