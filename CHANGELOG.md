# 更新日志

本项目遵循 [语义化版本](https://semver.org/lang/zh-CN/) 规范。

## [1.24.2] - 2027-01-01 — 仓库同步与发布工作流整理

### 工作流

- **GitHub 为主仓库** — 本地 git 远端整理为 `origin` → GitHub、`gitee` → Gitee 镜像；
  新增 `Sync to Gitee`（`sync-gitee.yml`）：master 分支 CI 通过后自动强制同步 master 与 `v*` 标签到 Gitee。
- **发布收敛为单入口** — `scripts/release.mjs` 只保留预检、推送 master、创建并推送 tag 到 GitHub，
  不再本地构建或直接调用 Gitee API；构建与双端 Release 全部由 `release.yml` 完成。
- **Release 工作流幂等化** — 发布说明统一取自 `CHANGELOG.md` 并同时用于 GitHub / Gitee；
  手动触发按输入 tag 检出；Gitee 侧先同步 tag、复用已有 Release 并更新说明、删除同名旧附件后再上传；
  GitHub 附件开启覆盖写入，支持重跑重发。
- **CI 触发简化** — 移除 paths 过滤，master 推送与 PR 均运行完整检查，作为 Gitee 同步的前置门禁。
- **文档同步** — README「发布新版本」重写为单流程说明；ROADMAP 更新工作流描述。

### 验证

- workflow YAML 语法校验通过；`npm run typecheck` / `npm run lint` / `npm test`（122 passed）通过；
- 发布 v1.24.2 实测 CI → Sync to Gitee → Release 全链路。

## [1.24.1] - 2027-01-01 — 界面去 AI 味优化

### 前端

- **首页去渐变与装饰** — 今日概览横幅由绿色渐变改为平铺信息条（去渐变、去发光）；
  统计卡片去掉左侧彩色竖条与悬停上浮动画；卡片统一放平（1px 边框、去阴影）；
  快捷操作去掉重复标题；顶栏去掉与页面标题重复的页名。
- **文案与字号收敛** — 删除各页与标题重复的副标题及首页复诊说明小字；全站字号统一为
  24 / 16 / 14 / 12 四档，表格、图表刻度与侧栏分组标题不再低于 12px。
- **装饰性颜色清理** — 药材分类、性别、金额、排行等装饰性彩色标签改为中性样式，
  仅保留逾期、未收、低库存、效期预警等语义色；金额合计不再用红色；`⚠` 字符改为文字。
- **交互与响应式** — 禁用态主按钮改为灰底灰字；移除页面淡入动画；窄屏下侧栏自动折叠为
  图标栏、双栏卡片堆叠、表格卡片内横向滚动、输入控件不溢出。

### 验证

- `npm run typecheck` / `npm run lint`：0 error；
- `npm test`：14 个文件 122 passed；`npm run build`：通过；
- 1440 / 1024 / 390 宽度与深浅主题截图核对通过；`npm run tauri:build` 打包验证。

## [1.24.0] - 2026-12-18 — 用药安全、财务可追溯与备份可靠性

### 安全（用药）

- **FEFO 出库排除已过期批次** — `select_batches_fefo` 此前按效期升序优先扣减，
  已过期批次因效期最早反而最先发给患者；现过滤掉效期早于今天的批次（效期为空的
  历史批次保留），过期批次应走报损流程，开方与手工出库均不得扣减。前后端库存预校验
  口径同步，避免"前端说够、后端扣减失败"。
- **配伍禁忌 / 过敏冲突强制复核** — 此前仅前端 Alert 提示、后端直接落库；现提交时
  若存在禁忌或过敏冲突必须二次确认，后端兜底校验并写审计日志（记录冲突详情与复核人），
  无确认令牌直接拒绝保存。

### 修复（财务与账目）

- **删除处方不再物理删除收款记录** — 改为将关联收款置 `status='void'` 并写作废原因，
  与"作废记录永久保留"承诺一致，日结作废汇总与审计链完整保留。
- **日结快照化** — 新增 `daily_settlements` 表，日结生成后固化当日实收/作废/待收，
  后续收款作废或重收不得追溯改写已打印的日结单。
- **热销药材统计口径统一** — `top_medicines` 金额由单帖改为 ×帖数，与营收总额同口径。
- **服务端价格调整审计与溢出保护** — 保留行内改价能力，但服务端比对药材档案价并记录
  审计；金额计算改用 checked 运算，异常输入返回清晰错误而非 release 下静默回绕。

### 修复（可靠性）

- **自动备份周期化** — 由仅启动时检查一次改为每 6 小时检查，当天无有效备份时自动创建；
  失败返回明确错误并在界面提示，不再静默跳过。备份清单原子写入（临时文件 + rename），
  WAL checkpoint 检查 busy 标志，孤儿与 pre_restore 备份不再误判为"当天已备份"。
- **批量导入幂等化** — 默认遇错整体回滚；重复导入按确定性批次键去重，不再重复追加库存。
- **自动更新完整性** — 强制要求 SHA256 且禁止重定向绕过下载白名单，缺失校验和时拒绝安装。
- **备份还原原子性** — 还原重开失败与迁移失败时回滚到 pre_restore 备份，避免停留在内存库或旧 schema。

### 前端

- 删除处方后失效日结汇总缓存，避免 30 秒内金额短期错误。
- 剂数 clamp(1,999) 统一用于总额计算；库存 badge 改用 ×剂数口径；演示模式删除处方同步作废收款。
- 次要文字对比度提升至 WCAG AA；补齐表头脏检查、Enter 提交、导入失败进度条、重复药材 rowKey 等交互细节。

### 工程

- 版本统一到 V1.24.0，软著申请材料按当前代码重新生成并对齐。

## [1.23.1] - 2026-11-29 — 仓库文档对齐（无用户可见行为变化）

### 工程维护

- **README 从 v1.17.0 对齐到 v1.23.0 现状** — 特性清单补齐 v1.18 后缺口（帖数煎服法、
  我的方剂、拼音码检索、行内改价与批量调价、效期预警可配、医师开方量 TOP20、
  首次使用向导、金额整数分）；数据库设计改为 11 张业务表（补 `app_settings` /
  `my_templates`）与 18 个迁移；配伍规则更正为 54 对（含临床变体，双向包含）；
  项目结构补 `stock_ledger.rs` / `mocks/` / `PaymentModal` / `MoneyInput` /
  `queryKeys` 等；测试章节对齐后端 114 + 前端 117 并更新覆盖清单；开发指南补
  「薄壳 + `*_impl` 可测核心」约定与库存账本入口；构建产物路径补 target triple；
  版本历史补 v1.10.0 ~ v1.23.0 九条。
- **ROADMAP 当前状态头部对齐 v1.23.0**（此前停留在 v1.19.0）。

### 验证

- 纯文档变更，无代码改动；发版例行门禁同过（cargo test 114 / clippy / fmt、
  tsc / eslint / vitest 117 / build）。

## [1.23.0] - 2026-11-28 — 收款组件化 + 时间口径 helper（架构评审候选全部收官）

### 修复

- **前端金额解析与后端语义分歧** — `parseYuanToCents` 此前接受负数、拒绝前导 `+`，
  与 Rust 侧正好相反；现对齐为拒负数、收前导 `+`（金额不存在负值场景）。
  该工具从零调用变为表单输入边界唯一入口。

### 变更（内部架构）

- **PaymentModal 组件** — 开方页（保存后收款）与历史页（补收/冲正重收）此前各养
  一份逐字节相同的收款表单（约 300 行，测试覆盖为零）；现收敛为唯一组件：
  表单 + 0 < 实收 ≤ 应收校验 + recordPayment + invalidatePaymentData 集中失效 +
  预填（应收额/开方医生）全部内聚，页面只传目标处方。新增组件测试钉住校验、
  预填与整数分提交。
- **MoneyInput 组件** — 4 处页面内联 `cents/100` + `Math.round(v*100)` 收敛为
  value 以分计的受控组件（开方明细单价、库存批次行内编辑、两处收款金额）；
  money.ts 新增 `yuanToCents`（与后端 yuan_to_cents 同语义）。
- **`push_audit_day_range`（后端）** — UTC 审计时间戳按本地日半开区间过滤的
  SQL 片段此前在 inventory/logs 两处逐字复制（v1.13.0 错账事故的口径约定只活在
  注释里）；现收敛为 mod.rs 唯一 helper（业务日期禁用已在文档注明），
  经 list_inventory_history / list_operation_logs 直调测试真身验证。

### 验证

- `cargo test`：114 passed；`cargo clippy -D warnings`：0 警告；`cargo fmt --check`：通过；
- `npx tsc --noEmit`：0 error；`npx eslint src`：0 error；
- `npx vitest run`：14 个文件 117 passed（含 PaymentModal 组件测试 4 断言）；
  `vite build`：通过。

## [1.22.0] - 2026-11-28 — IPC 三方对账 + 演示模式行为对齐

### 修复（演示模式行为，仅影响浏览器演示 `npm run dev`；生产 Tauri 窗口不受影响）

- **开方扣减不乘帖数** — mock 的 create_prescription 此前只按单帖用量扣库存、
  不存帖数/用法/患者关联；现与后端同语义：按 单帖用量 × 帖数 扣减并持久化帖数。
- **金额不重算** — 此前直接采信前端传入总额；现服务端按 Σ(单帖金额) × 帖数 重算。
- **允许负库存出库** — 此前无充足性校验；现与后端一致：任一药材总量缺口则整单
  报错（含缺口数字），不做部分扣减。
- **跨批次扣减漏回** — 此前删除处方只把整量回扣到记录的单一批次（扣减跨批时
  其余批次库存静默流失）；现按逐批次扣减明细精确回扣（对齐后端 pib 语义）。
- **get_patient_statistics 忽略 id 参数** — 现与后端同口径：按 patient_id 关联，
  历史数据回退姓名匹配。
- **配伍规则子集** — 8 对简化子集 → 51 对全量（十八反 41 + 十九畏 10，与
  compatibility.rs INCOMPATIBLE_PAIRS 逐条对齐），匹配从精确相等升级为双向包含
  （"生甘草"命中"甘草"、"白芍药"命中"芍药"）。

### 变更（测试架构）

- **契约测试升级为三方对账** — lib.rs `generate_handler!`（57 命令）为唯一事实：
  前端包装（54）与 mock 实现都不得超出注册面（超面 invoke 在 Tauri 窗口运行时才
  报错，vitest/演示模式均测不出）；3 个孤儿命令（get_medicine / get_patient /
  get_patient_prescriptions，前端复用列表接口）在 ORPHAN_COMMANDS 白名单附理由
  登记，白名单自身的准确性也由测试校验。
- **新增行为测试** `tauriMock.behavior.test.ts` — 钉住 mock 与后端关键业务语义：
  帖数扣减、金额重算、不足拦截、精确回扣、id 关联统计、双向包含配伍；
  mock 新增 `mockInvokeForTest` 测试直调入口（同步、共享 handler 表）。

### 验证

- `npx tsc --noEmit`：0 error；`npx eslint src`：0 error；
- `npx vitest run`：13 个文件 113 passed（含契约 6 断言 + 行为 4 断言）；
- 后端无改动，例行门禁同过（cargo test 114 / clippy / fmt）；`vite build` 通过。

## [1.21.0] - 2026-11-28 — 查询键工厂：前端缓存键收敛为唯一来源

### 修复（用户可见）

- **批量导入后库存历史抽屉不刷新** — 原手写失效清单漏了 `inventory-history`，
  导入写入的流水不会反映到库存页的历史抽屉；改走集中失效后由域函数保证覆盖。

### 变更（内部架构）

- **新增 `utils/queryKeys.ts` 查询键工厂** — 12 个文件 30 处内联 `queryKey` 字面量
  收敛为按域工厂（域根 `all` + 派生构造器）：键形状变更从"grep 全库手工对齐"变为
  "改一处工厂"；`['medicines', undefined, undefined, undefined]` 之类的 4 元缺省位
  键不再靠各页手工复制。
- **cacheInvalidation 键源切换到工厂** — K 常量表退役，域函数（库存/处方/收款）改为
  引用工厂域根；新增第四域函数 `invalidateMedicineData`。
- **golden 形状测试**（`queryKeys.test.ts`，7 断言组）— 键形状就是缓存契约：
  工厂产物与历史字面量逐元素一致被钉死，nullish 归一与"构造器产物必须是域根延长"
  的结构性前缀关系由测试保证。
- 页面内联键全部接线（Prescription/History/Inventory/Patients/MedicineList/Settings/
  Statistics/Dashboard/BatchImport/App/MainLayout/TemplateSelector）；
  `useCrudMutations` 的 queryKey 选项同样取自工厂域根。

### 验证

- `npx tsc --noEmit`：0 error；`npx eslint src`：0 error；
- `npx vitest run`：12 个文件 105 passed（98 + golden 7）；`vite build`：通过；
- 后端无改动，发版例行门禁同过（cargo test 114 / clippy / fmt）。

## [1.20.0] - 2026-11-28 — 库存账本模块：流水与扣减收敛为唯一入口

### 变更（内部架构，无用户可见行为变化）

- **新增 `commands/stock_ledger.rs`** —
  - `record_stock_change`：`inventory_history` 流水的**全库唯一 INSERT**。
    此前 8 份字面量拷贝散布 4 个文件（入库/出库/调账/批量导入×2/处方出库/退库×2），
    v1.18.0 金额迁移曾被被迫横扫全部拷贝；收敛后 schema 再变只动一处。
  - `deduct_stock_fefo`：FEFO 扣减的**唯一应用入口**（开方扣减与出库两条手写循环收敛），
    拥有"总量不足报缺口、不做部分扣减、逐批流水必写"的不变量；
    调用方只消费返回的扣减计划做外延（开方写 pib 扣减明细、出库逐批记操作日志）。
  - `select_batches_fefo` / `BatchDeduction` 自 inventory.rs 原样迁入。
- **职责边界**：处方删除的回扣 helper（restore_*）留在 prescription.rs——它们承载
  "删除处方"的业务语义（pib 明细、fallback 批次策略），仅通过账本共享流水写入。
- **防漏守卫测试** `test_history_insert_is_centralized` — 扫描全部 Rust 源码，流水
  INSERT 生产字面量只允许出现在 stock_ledger.rs（复贴回潮直接测试失败；测试 fixture
  列清单不同不受影响）。

### 验证

- `cargo test`：114 passed（113 + 新守卫）；`cargo clippy -D warnings`：0 警告；
  `cargo fmt --check`：通过；
- 前端无改动，例行门禁同过（`tsc` / `eslint` / `vitest` 98 passed / `vite build`）。

## [1.19.0] - 2026-11-28 — 命令薄壳化 + 模拟测试清零 + 三处交互缺陷修复

### 修复（用户可见）

- **侧栏菜单接入未保存拦截**（P1）— 原侧栏 `<Link>` 直连导航不经过脏检查，
  开方途中点击任意菜单项会**静默丢失**已录入处方（拦截此前只覆盖 Ctrl+1~9）。
  现抽出 `navigateWithGuard` 统一入口，侧栏点击与快捷键共用同一确认弹窗。
- **收款后患者消费统计漏失效**（P2）— 开方页收款弹窗原手写失效清单缺
  `['patient-statistics']`，收款后患者抽屉的消费统计显示旧数；改为统一走
  `invalidatePaymentData`（与 History 页同源）。
- **开方页库存兜底加载必报错**（P2）— `fetchQuery` 缺 `queryFn`（react-query v5
  直接抛 Missing queryFn），复制处方后库存未加载时提交会误报"加载失败"；
  补齐 `queryFn` 与 `staleTime` 后兜底路径真正可用。

### 变更（测试架构，无用户可见行为变化）

- **8 个高风险命令薄壳化** — `update_stock` / `adjust_stock` / `list_inventory_history` /
  `list_operation_logs` / `list_expiring_batches` / `get_dashboard_data` /
  `batch_import_medicines` / `list_prescriptions` 拆出 `*_impl(&Connection)` 可测核心，
  命令壳只保留参数解包 + `state.lock()`（Tauri 测试无法构造 `State`，impl 即测试接缝；
  与既有 `create_prescription_impl` / `record_payment_impl` 同模式，IPC 形态不变）。
- **模拟测试清零** — tests.rs 18 处"复写 SQL 模拟"全部改为**直调真身 impl**。
  其中 2 处模拟 SQL 已与生产漂移（低库存聚合的分组键不一致、效期窗口缺
  `'localtime'`），转换后顺带修正；效期测试 fixture 改为相对当天日期，不再随时间腐烂。
  `update_stock` 的 FEFO 出库路径首次获得端到端真身覆盖。
- 清理测试遗留的 `Arc` 占位与注释；文档同步（ARCHITECTURE 测试地图与代码约定、
  ROADMAP 技术债清单）。其余命令薄壳化按域后续推进。

### 验证

- `cargo test`：113 passed；`cargo clippy -D warnings`：0 警告；`cargo fmt --check`：通过；
- `npx tsc --noEmit`：0 error；`npx eslint src`：0 error；
- `npx vitest run`：11 个文件 98 passed；`vite build`：通过。

## [1.18.0] - 2026-11-20 — 金额全面改为整数分存储与传输（迁移 018）

### 变更（数据层）

- **迁移 018：金额列重建为 INTEGER 分** — 6 张表 8 个金额列改为整数分：
  `inventory.price`、`prescription_items.price/amount`、`prescriptions.total_amount`、
  `inventory_history.price/total_amount`、`payments.amount`、
  `prescription_item_batches.price`。迁移按 `ROUND(x * 100)` 换算；
  `inventory_history` 的两列**保留 NULL 语义**（历史无价记录不折算为 0）。
- **迁移机制支持临时关闭外键** — 迁移文件首行标记 `-- @foreign_keys=off` 时，
  `run_migrations` 在事务外 `PRAGMA foreign_keys=OFF`，提交前执行
  `PRAGMA foreign_key_check`，通过后恢复 `ON`；表重建不再被外键引用阻断。
- **迁移前自动备份** — 执行 018 前通过 `VACUUM INTO` 生成
  `pre_migration_018_<时间戳>.db`；迁移失败时保留该文件供人工回滚。

### 变更（应用层）

- **Rust 侧统一 `Cents = i64`** — 模型字段改为 `*_cents`；金额计算只在
  `cents_mul(quantity, price_cents)` 做一次四舍五入，统计聚合在 SQL 内取整；
  IPC 参数 `record_payment.amount_cents`、`update_inventory_price.price_cents`。
- **前端统一整数分** — `types` 与 `api/tauri.ts` 改用 `*_cents`；各页面展示走
  `formatCents`，表单/CSV 边界用 `parseYuanToCents`；演示 mock 内部同样以分记账。
- **数量与阈值不变** — `quantity`、`min_stock` 仍为 `REAL`（克数 / 阈值，非金额）。

### 升级提示

- 本版本数据库**不可逆**：升级后旧版本无法正确读取整数分金额。降级前请先用
  `pre_migration_018_*.db` 备份恢复数据库。
- 建议升级前手动创建一次完整备份（迁移流程自身也会生成上述自动备份）。

### 验证

- `cargo test`：113 passed（含迁移重建、`ROUND` 换算、外键检查与逐表金额比对 fixture）；
- `npx tsc --noEmit`：0 error；`npx eslint src`：0 error；`npx vitest run`：11 个文件 98 passed。

## [1.17.1] - 2026-11-20 — 版本号同步覆盖 lockfile + 版本/文档漂移对齐（无用户可见行为变化）

### 工程维护

- **`version:sync` 覆盖 package-lock.json** — 以 `package.json` 为 SSOT，同步根条目与
  `packages[""]` 的 `version`；采用锚点文本替换（`"name"` 后紧跟的 `version`），保留缩进与
  其余字段原样，不做 JSON 重排。lockfile 缺失、JSON 解析失败、结构不符或匹配数不为 2 时
  警告跳过并提示人工检查，不中断脚本。
- **版本/文档漂移清理** — lockfile 根版本由 1.15.0 补齐到 1.17.0；用户操作手册的软件/文档
  版本与页脚适用版本对齐 V1.17.0；ARCHITECTURE 测试地图更正为后端 105 + 前端 90；
  软著申请指南在原处注明 V1.16.0 为**登记冻结版本**，不随仓库升版变动。

### 验证

- `npx tsc --noEmit`：0 error；`npx eslint src`：0 error；
- `npx vitest run`：10 个测试文件 90 passed。

## [1.17.0] - 2026-10-30 — 全面复审：修真 bug + 收紧安全面 + 清理文档腐化与遗留脚本

### 修复（重要）

- **「复制到处方」丢失复诊提醒** — 复制 payload 缺 `follow_up_days`：复诊主动线
  （首页应诊列表 → 查看处方 → 复制到处方）恰恰最需要带上提醒设置，丢失会让看板
  「今日应复诊」在复诊后静默消失。现 hook 写入、开方页消费端均携带该字段
  （开方页"最近 3 张一键载入"路径此前已正确，本次补齐复制路径）。
- **应用锁 setup 可绕过旧 PIN 换锁** — `security_setup_lock` 此前对已启用的锁也能直接
  重设 PIN（无需旧 PIN），构成绕过校验的后门。现已启用时拒绝并引导走「修改 PIN」
  （强制验旧）；演示模式同步语义；新增防绕过回归测试。

### 安全加固

- **CSP img-src 收紧** — 移除任意 `https:` 图片源（应用无远程图片需求），
  收敛为 `'self' data: asset: http://asset.localhost`；`connect-src` 保持仅 gitee.com
  （更新器专用，且下载在 Rust 侧执行）。

### 遗留清理（第一轮分析即标记、本轮执行完毕）

- **install.bat / uninstall.bat 重写为免管理员路线** — 原脚本仍是 v1.11.0 时代的
  perMachine 方案（要管理员、装 `%ProgramFiles%`、写 HKLM），与 v1.12.0 起的
  currentUser 策略矛盾。现安装到 `%LOCALAPPDATA%\中药材销售管理系统`、写 HKCU
  卸载入口（UninstallString 指向同目录 uninstall.bat），文件被占用时给出明确提示；
  卸载保留业务数据并提示旧版（HKLM）残留走系统面板清理。`distrib/` 副本同步。
- **删除过时的 `使用说明.md`** — 停留在 v0.3.0 且面向开发者，与
  `docs/用户操作手册.md`（终端用户）长期并存易混淆；开发内容已由
  README 与 `docs/ARCHITECTURE.md` 覆盖。

### 文档保鲜

- **ARCHITECTURE.md 适配拆分后结构** — 架构图与目录表改指 `commands/` 十域布局、
  补 security.rs 与 cacheInvalidation/settlementPrint；新增 §3.7 数据安全（应用锁 +
  备份加密机制）；迁移数 16 → 17；测试地图刷新（后端 105 / 前端 90）；
  §6 拆分预案标记为已完成并指向 ROADMAP 挂起项。
- **软著申请指南刷新** — 登记版本 V1.16.0、源程序量 25544 行 / 81 文件、手册 25 页；
  著作权人待决事项落定（仓库署名统一「东方本草」，申请表按登记要求填自然人姓名）；
  更正"未提交文件不进材料"的旧说明（生成器 v1.16.0 起按文件系统扫描）。
- **README 修正四处过时** — 开发模式 `cd tauri_app`（目录已不存在）、Node ≥ 18
  （实际 engines ≥ 20.19）、项目结构树根目录名、「添加新的 Tauri 命令」仍指向
  commands.rs（现为 commands/<域>.rs + 域全路径注册 + mock 同步提醒）。

### 测试补强

- **cacheInvalidation 契约测试（4 个）** — 锁定三个域失效函数必须覆盖的键前缀
  （处方域含 `patient-*` 派生键、收款域不含库存键等），防未来改动再漏键。
- 后端 `security_setup_lock_impl` 防绕过回归测试。

### 验证

- `cargo test --lib`：105 passed / 0 failed；`cargo clippy -D warnings`、`cargo fmt --check`：通过；
- `npx tsc --noEmit`：0 error；`npx eslint src`：0 error；
- `npx vitest run`：10 个测试文件 90 passed。

## [1.16.0] - 2026-10-30 — 技术架构债清理 + 工具链保鲜（无用户可见行为变化）

### 架构重构

- **commands.rs 单体拆分（执行既定预案）** — 5400+ 行、57 个 IPC 命令按业务域拆为
  `src-tauri/src/commands/` 目录：`medicine` / `inventory` / `prescription` / `patient` /
  `settings` / `payment` / `stats` / `import_export` / `logs` / `backup` 十个域文件 +
  共享辅助与行映射留在 `mod.rs` + 跨域单测独立 `tests.rs`。机械搬移不改任何函数体；
  `lib.rs` 的 `generate_handler` 改为域全路径（`commands::payment::void_payment`，
  tauri 命令宏按定义模块解析），共享符号经 `pub(crate) use` re-export 保持
  `crate::commands::*` 路径稳定（security.rs / updater.rs / backup.rs 引用无需改动）。
- **迁移注册防漏** — 新增测试校验 `migrations/` 目录下 `.sql` 文件与 `db.rs` 的
  `MIGRATIONS` 数组**一一对应且顺序一致**：此前新增迁移忘记注册会静默不生效
  （用户库永远升不上来），现在 CI 直接失败。
- **日结边界统一半开区间** — 收款日结从 `paid_at <= '当日 23:59:59'` 闭区间改为
  `[当日 00:00, 次日 00:00)` 半开区间（作废汇总同步），与项目其余时间筛选口径一致；
  23:59:59.5 收的款不再被漏进次日。
- **前端缓存失效集中化** — 新增 `src/utils/cacheInvalidation.ts`：按业务域提供
  `invalidatePrescriptionData` / `invalidateStockData` / `invalidatePaymentData`，
  替换开方/历史/库存三页共 6 处手写失效清单（`['prescriptions']` 前缀匹配不到
  `['patient-prescriptions']` 的坑已实际踩过两次）。顺带补上此前遗漏的
  `patient-recent`（复诊"最近处方"）失效。
- **演示模式契约测试** — 新增 `tauriMock.contract.test.ts`：静态扫描 `api/tauri.ts`
  全部 invoke 命令名，断言 mock 逐个有实现且无遗留死命令——mock 与 Rust 后端
  双实现的"覆盖面漂移"（演示模式报未知命令）由测试兜底。

### 工具链保鲜

- **npm 小版本全部升到 semver 上限**：react/react-dom 19.3.1、@tauri-apps/api+cli 2.12.4、
  @tanstack/react-query 5.105、vite 7.3.7、vitest 4.1.12、typescript-eslint 8.72.1、
  dayjs / pinyin-pro / read-excel-file / user-event 等。
- **Rust 依赖锁文件整体刷新**（cargo update），104 个后端测试全量回归通过。
- **软著材料生成器适配 commands/ 目录** — `copyright-package.mjs` 改为文件系统扫描源码
  （不再依赖 git ls-files，未提交的新文件同样进鉴别材料），排序前段指向
  `src-tauri/src/commands/`，当前源程序量 25544 行 / 81 文件。
- **大版本升级轨道立项（不在本版实施）**：antd 6（含 icons 6，移除 React 19 兼容补丁）、
  react-router 7、vite 8、eslint 10、typescript 7、@types/node 26——详见
  `docs/ROADMAP.md`「技术债与升级轨道」，一次一个专项 + 全量回归，不与功能混版。

### 挂起项（写入 ROADMAP，防遗忘）

- 金额 f64 → 整数分（与下一个涉及金额的业务迁移合并做）；患者/库存服务端分页
  （数据量到数千条再做）；mock 行为级对账（覆盖面已有契约测试兜底）。

### 验证

- `cargo test --lib`：104 passed / 0 failed（新增迁移防漏测试；拆分后全量等价回归）；
- `cargo clippy --all-targets -- -D warnings`、`cargo fmt --check`：通过；
- `npx tsc --noEmit`：0 error；`npx eslint src`：0 error；
- `npx vitest run`：9 个测试文件 86 passed（新增 2 个 mock 契约测试）。

## [1.15.0] - 2026-10-30 — 业务闭环：收款作废/冲正 + 复诊提醒 + 日结打印；协议更换 AGPL-3.0

### 新增

- **收款作废（账务冲正）** — 新增 `void_payment` 命令与迁移 017（payments 追加 `status`/`voided_at`/`voided_by`/`void_reason`）。处方历史页对已收处方可「作废收款」（原因必填，强制留痕）：作废后处方回到**待收**，可重新收款修正金额（视为冲正，恢复有效并刷新收款时间）；作废留痕**刻意保留**——日结按作废日单列「作废 N 笔 · ¥X」，对账差异先查作废。收款列新增「已作废」红色标识。
- **复诊提醒（差异化功能）** — 开方时可选「N 天后复诊」（3/7/10/14/21/30/60/90，缺省不提醒），存入 `prescriptions.follow_up_days`；首页看板新增**「今日应复诊」卡片**（含逾期天数红色标签），口径为**每位患者最新一张处方**——复诊后开新方自动替换/清除旧提醒，无需手动"标记完成"。「查看处方」直达历史页详情（可一键复制到处方）。
- **日结单打印** — 日结弹窗新增「打印日结单」：诊所抬头 + 已收/待收/作废三栏汇总 + 按方式小计 + 收款明细 + 制单/复核签字栏，走系统打印对话框（可另存 PDF）；患者姓名等动态内容经 HTML 转义防 XSS（`utils/settlementPrint.tsx`）。
- **开方键盘选药** — 药材搜索框支持 **↑/↓ 移动高亮 + Enter 加入处方**（鼠标悬停同步高亮、高亮项自动滚入视野）；中文输入法组词状态的 Enter 不触发选药（isComposing 拦截）。
- **重名患者显式提示** — 患者姓名与多位档案重名时，开方页在姓名下方黄字提示"已有 N 位同名患者，本处方将不关联具体档案"——把此前的静默降级显式化，避免"以为关联了档案"的错觉。

### 修复（重要）

- **作废收款被误判为已收** — 「待收」判定（日结/列表）此前只看是否存在收款记录，收款作废后处方仍显示已收、日结也不减收入；现统一按 `status='ok'` 判定（`NOT EXISTS ... AND status='ok'`），日结已收明细排除作废记录。
- **键盘选药在测试环境崩溃** — jsdom 未实现 `Element.prototype.scrollIntoView`，新增全局垫片（`src/test/setup.ts`）。

### 协议变更

- **MIT → GNU AGPL-3.0-or-later**（自本版本起）：诊所/个人仍可免费使用与修改；衍生版本（含二开分发与线上服务）必须同样以 AGPL-3.0 开源，防止闭源打包售卖；著作权人保留双重授权能力（商业闭源授权单独洽谈）。v1.14.0 及更早历史版本按其发布时的 MIT 协议授权，不受追溯影响。`LICENSE`（含统一著作权署名"东方本草"）、README、`package.json`、`Cargo.toml`、用户手册同步更新。

### 文档

- **用户操作手册 V1.15.0** — 9.4 收款作废与冲正、7.8 复诊提醒、9.5 日结单打印、FAQ 更新，附录 B/C/D 同步。

### 验证

- `cargo test --lib`：103 passed / 0 failed（新增收款作废全流程、复诊提醒口径 2 个回归测试）；
- `cargo clippy --all-targets -- -D warnings`、`cargo fmt --check`：通过；
- `npx tsc --noEmit`：0 error；`npx eslint src`：0 error；
- `npx vitest run`：8 个测试文件 84 passed。

## [1.14.0] - 2026-10-30 — 数据安全与合规：启动应用锁 + 备份加密 + 还原校验收紧

### 新增

- **启动应用锁（PIN 门禁）** — 启用后每次启动需输入 PIN 码（4~12 位数字）才能进入系统，锁定期间主界面与所有数据查询完全不挂载（`SecurityGate` 挡在路由之外，fail-closed：状态查询失败不放行）。PIN 不存明文：PBKDF2-HMAC-SHA256（16 字节随机盐 + 12 万轮迭代）后存 `app_settings`；连续输错 5 次锁定 300 秒，锁定截止时间持久化到数据库，**重启应用无法绕过**。入口：设置页「数据安全」卡片 + 首次使用向导新增第 3 步「安全保护」（选填）。
- **8 位恢复码** — 启用应用锁时生成（仅展示一次），忘记 PIN 时在解锁界面凭其重置应用锁，是唯一的应用内恢复途径；恢复码同样只存哈希，错误尝试与 PIN 共用同一条失败计数/锁定状态（防绕过）。修改 PIN 不改变恢复码。
- **备份文件加密（Windows DPAPI）** — 手动备份、每日自动备份、还原前自动备份默认以 DPAPI 加密（`CryptProtectData`），密钥由当前 Windows 账户派生：备份文件被复制到其他电脑/其他账户无法解密。清单追加 `encrypted` 标记，`checksum` 仍为明文 SHA256（还原时先解密再校验，完整性口径不变）；加密失败即中止备份，不生成明文副本。可在设置页关闭（旧备份仍按其清单状态处理，向后兼容）。
- **备份列表新增「加密」列** — 区分加密/明文备份；演示模式同步全部新命令与锁定策略。

### 修复（重要）

- **无清单备份被静默还原** — 旧实现在备份清单缺失或缺少校验值时**跳过校验直接还原**，被篡改/不完整的备份可无感覆盖当前库。现强制要求清单存在且包含校验值，缺任一直接拒绝还原；校验不匹配拒绝并保留当前库。逻辑抽出为 `restore_backup_impl` 供单测覆盖。
- **种子药材数量注释漂移** — `db.rs` 测试常量注释仍写 "= 400 味"（013 迁移后实为 488 味），注释与实际口径不一致，已更正。

### 文档

- **用户操作手册 V1.14.0** — 新增「数据安全」设置说明（应用锁、恢复码、备份加密的适用范围与限制），修订记录追加 v1.14.0。
- **README** — 特性清单、系统设置、项目结构、测试计数同步（后端 85 → 101）。

### 安全说明（残余风险，后续迭代）

- 主数据库文件本身仍为明文 SQLite（本版保护的是"启动门禁 + 备份外泄"两个面）；整库加密（SQLCipher）规划为后续版本；
- DPAPI 加密的备份与当前 Windows 账户绑定：跨电脑迁移需在原机解密或关闭加密后重新备份；
- 未配置代码签名证书前，更新链路的 SHA256 校验仍为同源校验（防损坏不防渠道替换）。

### 验证

- `cargo test --lib`：101 passed / 0 failed（新增 PIN 哈希往返、PIN 规则、锁定状态机、恢复码流程、DPAPI 加解密与篡改检测、加密备份往返、还原强制校验 4 场景等 16 个测试）；
- `cargo clippy --all-targets -- -D warnings`、`cargo fmt --check`：通过；
- `npx tsc --noEmit`：0 error；`npx eslint src`：0 error；
- `npx vitest run`：8 个测试文件 84 passed。

## [1.13.0] - 2026-10-27 — 收款/日结 + 首次使用向导；三个高危缺陷修复

### 新增

- **收款与日结** — 处方开立时可登记实收金额（现金/微信/支付宝/转账/其他，允许向下抹零，不允许 0 元或超过应收），History 页新增「收款登记」弹窗与「日结」视图（已收/待收、按收款时间归日），处方列表显示收款状态；新增迁移 016 建立 `payments` 表（一处方一条，删除处方时同步清理）。
- **首次使用向导** — 全新安装首次启动弹出三步向导（诊所信息 → 库存预警天数 → 完成），保存到 settings 表并写入 `first_run_done`，可在设置页重新配置。

### 修复（重要）

- **日结/看板/统计的时区错账** — 历史实现把本地墙上时间写入 `prescriptions.created_at` 之后又用 `date(created_at,'localtime')` 做二次时区转换，UTC+8 下 16:00~24:00 开立的处方会被统计到**次日**（日结、今日销售额、销售趋势、医生统计全部受影响）。现统一口径：**业务日期以本地墙上时间存储、直接按 `date(created_at)` 比较**，审计类时间戳（`payments.paid_at`、`inventory_history.created_at`、`operation_logs.created_at`）仍以 UTC 存储并以半开区间换算；新增 `normalize_local_datetime` 校验开方日期（支持 `YYYY-MM-DD` 与 `YYYY-MM-DD HH:MM:SS`），不再依赖列默认值。
- **备份还原在 Windows 上必然失败** — 旧实现在 SQLite 连接仍持有时 `rename` 覆盖数据库文件，Windows 返回 `os error 5`（拒绝访问），还原功能实际不可用。现改为 `DbState::replace_with_file`：持写锁先把连接替换为内存库以释放文件句柄 → 清理 `-wal`/`-shm` → rename → 重开连接 → 补跑迁移；还原前自动生成 `medicine_system_pre_restore_<时间戳>` 备份，失败路径自动恢复原库并在错误信息中提示回退备份。
- **收款金额校验缺失** — 后端此前允许 0 元或超过应收金额的收款（0 元会让"待收"判定误判为已结清，超额会让日结虚高）；现前后端都限制 `0 < 实收 <= 应收 + 0.01`，后端为最终防线。
- **修改收款金额会刷新收款时间** — UPSERT 的 UPDATE 分支会写回 `paid_at = CURRENT_TIMESTAMP`，把历史收入挪到当天日结；现保留首次收款时间。
- **出库金额浮点尾差** — `inventory_history` 出库金额未走 `round_amount`，累计后与处方金额差 0.01；已统一。
- **前端构建失败** — 收款/日结与首次向导的未完成代码存在未导入的 `Form`/`Radio`、未定义的 `appSettings`/`queryClient`，`tsc` 报错使 `npm run build` 失败；已补齐并重跑类型检查。

### 文档与软著材料

- **源程序鉴别材料分页翻倍** — 生成器给每行套了 `display:block` 的 `<span>` 之后仍用换行连接，浏览器把它渲染成"行+空行"，60 页材料实际打印出 120 页（页眉「共 60 页」对不上）。现改为无换行拼接，实测打印 60 页、每页 50 行（`scripts/copyright-package.mjs`）。
- **鉴别材料取样重排** — 按业务重要性排序源文件，前 30 页覆盖后端核心 `commands.rs`，后 30 页覆盖 `src/utils`、`src/types`、`src/theme`；排除测试与构建配置，并在 `line-count.txt` 输出前/后段覆盖清单便于自查。
- **新增用户手册打印版** — `scripts/manual-print.mjs` 把 Markdown 手册渲染成固定 A4 分页、带「软件名 + 版本号 + 第 N 页 / 共 M 页」页眉的 HTML（当前 21 页），供软著文档鉴别材料提交；`npm run copyright` 一并生成。
- **用户操作手册 V1.13.0** — 新增第 9 章「收款与日结」，补充首次使用向导、还原前自动备份说明，追加附录 A~D（数据库表结构、设置项、错误提示对照、修订记录）。
- **软著申请指南重写** — 登记版本 V1.13.0、源程序量 22604 行 / 64 文件、材料清单与自检清单更新，并标注著作权人署名不一致、首次发表日与完成日冲突两项待决事项。

### 验证

- `cargo test --lib`：85 passed / 0 failed（新增时区口径、收款校验、还原替换等回归测试）；
- `npx tsc --noEmit`：0 error；`npx eslint src`：0 error；
- `npx vitest run`：8 个测试文件 84 passed；
- `npx vite build`：成功；
- `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`：通过；
- 软著材料：`source-listing.html` 打印 60 页、`manual-print.html` 打印 21 页（Edge headless 实测，页数与页眉一致）。注：NSIS 安装包构建需在普通 Windows 终端执行。

## [1.12.2] - 2026-10-05 — 恢复自定义安装目录

### 优化

- **安装目录可自定义** — 1.12.1 的安装器无条件把目录重定向到用户目录，剥夺了自定义能力。现改为**条件重定向**：仅当选中的目录正是旧版（HKLM 登记）的安装目录时，才重定向到当前用户目录（旧程序可能仍在运行且杀不掉提升实例、旧目录可能无写权限）；用户自定义的其他目录（如 `D:\MyApps`）完全尊重其选择——该目录会写入 HKCU，**后续静默更新自动沿用同一目录**。

### 逻辑说明

- 默认目录仍是 `%LOCALAPPDATA%\中药材销售管理系统`；
- 静默更新沿用上一次安装目录（HKCU 登记），自定义目录跨版本保持；
- 旧版登记目录的重定向仅在升级场景出现一次，清理旧版残留后不再触发。

---

## [1.12.1] - 2026-10-05 — 修复覆盖安装被运行中程序锁死的问题

### 修复（重要）

- **交互安装报"无法打开要写入的文件"** — v1.12.0 的 currentUser 安装器会沿用注册表里的旧全机安装目录（如 `D:\Program\中药材销售管理系统`）或用户手动选回旧目录：旧程序仍在运行时文件被锁（其进程查杀在 currentUser 模式只覆盖当前用户进程，杀不掉提升权限运行的旧实例），且对旧目录可能无写权限。现通过 NSIS 官方 `installerHooks` 钩子在文件写入前**强制把安装目录重定向到当前用户目录**（`%LOCALAPPDATA%\中药材销售管理系统`，与业务数据同侧），不再写入旧目录——无论旧程序是否运行、以何种权限运行，都能装成功。
- 旧目录残留仍由应用启动时的一次性迁移引导（打开系统「安装的应用」面板）清理，不受本改动影响。

### 使用提示

- 从 v1.11.0 及更早版本升级：直接在应用内点「立即更新」（静默流程），或运行新版安装包——两种方式都会装到用户目录，不再依赖旧目录可写。
- 更新完成后从新的桌面/开始菜单图标启动，并按启动提示清理旧版本残留。

---

## [1.12.0] - 2026-10-05 — 更新免管理员权限（安装模式迁移）

### 修复（重要）

- **更新时弹 UAC 管理员权限确认** — 安装包此前为 `perMachine`（全机安装，登记 HKLM），NSIS 静默更新也会触发 UAC 提权：对非技术用户是恐吓性弹窗（点"否"即更新失败），标准账户（无管理员密码）则永远无法更新。现切换为 `currentUser`（按用户安装，登记 HKCU、装到用户目录）：**安装与更新全程零弹窗零提权**，与业务数据本就按用户存放（AppData）的语义一致，数据零迁移。

### 新增

- **旧版残留一次性迁移引导** — 存量用户是全机安装，新版安装器会装入用户目录形成双份（旧图标指向旧版、版本永远落后、反复提示更新）。现启动时自动读 HKLM 卸载登记检测旧版残留：已运行新版时弹一次性引导，直达系统「安装的应用」面板卸载旧版（"暂不"后不再提示）；尚未迁移时在更新确认弹窗中说明"更新后请从新图标启动"。
- 残留检测用 winreg 只读注册表；清理引导走系统面板（opener 插件），**不从注册表数据派生命令执行**，无注入面。

### 说明

- 存量用户本次更新后的安装位置：`%LOCALAPPDATA%` 下（新装同样无需管理员）；旧目录清理可选，不影响新版本使用。
- 便携版（medicine-system.exe）不受影响。

---

## [1.11.0] - 2026-10-05 — 使用者视角体验优化（P1+P2 全量落地）

### 新增

- **诊所抬头打印（迁移 015）** — 设置页新增"诊所信息"卡片（名称/地址/电话），打印处方笺自动以诊所名称为大标题、副标题显示"中药处方笺 #编号"、底部带地址与电话；未配置时保持默认标题。
- **复诊一键复用** — 开处方页输入患者姓名后，自动浮现"该患者最近处方"（最近 3 张：编号/日期/味数/金额/诊断），点击即整体载入（药材 + 剂量 + 诊断 + 帖数 + 煎服法一并带出），复诊动线从"历史页搜索→复制→跳转"四步缩为一键。已有内容时先确认覆盖。
- **我的方剂（个人模板，迁移 015）** — 开处方页新增"另存为我的方剂"按钮，把当前处方（药材/剂量/主治）存为个人模板（同名覆盖，记操作日志）；方剂模板选择器新增"我的方剂"分类（金色标签置顶显示，支持删除）。
- **拼音码搜药** — 开处方页药材检索支持全拼与拼音首字母（如 `dh`→大黄/当归、`gc`→甘草），匹配名称/别名/拼音三路；搜索实时过滤。
- **医师开方量统计** — 销售统计页新增"医师开方量 TOP 20"卡片（处方数 + 总金额，按开方人聚合，与统计区间联动）。
- **窗口位置记忆** — 接入 window-state 插件，退出时保存窗口位置与尺寸，下次启动原样恢复。

### 优化

- **效期预警天数可配置** — 设置页可改（1~365 天，缺省 30），即时作用于库存页近效期筛选、效期标签与首页预警。

---

## [1.10.0] - 2026-10-04 — 处方帖数/煎服法 + 库存批量定价

### 新增

- **处方帖数与煎服法（迁移 014）** — 开处方页新增"帖数"（默认 1，1~999）与"煎服法"（常用预设 + 自定义输入）。语义约定：明细数量为单帖用量；**总金额 = 单帖合计 × 帖数**（开方页实时显示"单剂 ¥X × N 帖"）；**库存出库按 单帖用量 × 帖数 扣减**（抓七剂扣七倍的药）；删除处方的批次回扣按已记录总量，历史数据回填帖数=1 完全兼容。Rust 侧新增乘法语义测试（总金额 700 / 扣减 35g 双断言）。
- **打印处方笺带用法** — 处方笺新增"剂数：N 剂 · 用法：…"行（煎服法留空时默认显示"水煎服"），合计行标注帖数。
- **库存批量定价（P0 落地工具）** — ①库存页"单价"列支持行内直接编辑（失焦保存，记操作日志）；②新增"按分类批量调价"：选分类 → 设为固定价 或 按现价上浮/下浮百分比（-95%~500%，仅对现价>0 的批次生效），一条命令完成全店核价，专治新装诊所 488 味药材逐味改价的落地痛点。

### 校验

- 全量回归：typecheck / vitest 84 例 / lint / cargo fmt / clippy / cargo test 80 例（新增帖数语义测试）全绿。

---

## [1.9.2] - 2026-10-04 — Release 工作流根因修复（Gitee 同步首次全自动跑通）

### 修复（重要）

- **CI 同步 Gitee 三连败的真正根因** — Gitee 创建 Release 接口要求 `body`（发布说明）字段必填，工作流此前只传 tag_name/name/prerelease/target_commitish，被 400 `"body is missing"` 拒收（v1.8.3/v1.9.0/v1.9.1 三次失败同因）。本地脚本因始终携带 CHANGELOG 摘录而一直成功，曾误导排查方向为令牌问题——实际新旧令牌均有效。
- 现从 CHANGELOG.md 提取对应版本的发布说明写入 `body`，中文经临时文件以 `--data-urlencode` 传参规避命令行编码问题；创建失败自动复用已有 Release；上传逐个校验 curl 退出码。本版本即为修复后的首次全自动双端发布验证。

---

## [1.9.1] - 2026-10-04 — 文档同步与发布链路验证

### 变更

- **文档数字同步** — README / ROADMAP / 用户操作手册 / 软著申请指南中的"400 味药材、53 张模板"统一更新为 488 味、169 首（历史版本记录保留原貌）。
- **验证 CI 全链路** — 更新 GitHub Secrets 的 GITEE_TOKEN 后，以本版本实测 Release 工作流的「同步发布到 Gitee」步骤（软件功能与 v1.9.0 一致，无代码变更）。

---

## [1.9.0] - 2026-10-03 — 内置药材库扩至 488 味 + 方剂模板扩至 169 首

### 新增

- **内置药材库 400 → 488 味（迁移 013）** — 补齐《中药学》教材范围的临床常用药缺口：三七、五味子、石菖蒲、蜈蚣/全蝎/僵蚕/地龙、麝香/苏合香/安息香、牛黄、茵陈/金钱草/萆薢/猪苓、决明子/谷精草/密蒙花、三棱/莪术/泽兰、止血类（大蓟/小蓟/地榆/槐花/槐角/侧柏叶/白茅根/茜草/蒲黄/炮姜）、收涩类（乌梅/芡实/金樱子/桑螵蛸/海螵蛸/覆盆子/莲须/赤石脂/禹余粮/麻黄根/浮小麦）、理气类（柿蒂/刀豆/化橘红/橘红）等，每味含别名/性味归经/功效/主治/用法用量/禁忌完整字段，随迁初始化库存（金额单位元/g）。
- **方剂模板 53 → 169 首** — 补齐《方剂学》主要分类：新增泻下剂（大承气汤/温脾汤/麻子仁丸等 9）、清热剂 14（犀角地黄汤/白虎汤系/清胃散/玉女煎/五味消毒饮/千金苇茎汤等）、补益剂 11（肾气丸/右归丸/左归丸/生脉散/沙参麦冬汤等）、理血剂 11（补阳还五汤/温经汤/生化汤/黄土汤等）、祛湿剂 10（五苓散/猪苓汤/三仁汤/甘露消毒丹/八正散等）、治燥剂 7（杏苏散/桑杏汤/麦门冬汤/百合固金汤等）、固涩剂 7（四神丸/金锁固精丸/固冲汤等）、治风剂 6（镇肝熄风汤/大定风珠/牵正散等）、温里剂 6、理气剂 6、祛痰剂 8、和解剂 4、安神剂 4、解表剂 5 等，共 19 个分类。
- **模板药材零缺口校验** — 169 首方剂全部药材在 488 味药材库中精确匹配（此前个别炮制品未命中），开方页套用模板不再出现"未找到"药材。
- **模板选择器体验** — 弹窗增加结果数量统计（共 N 首/分类/关键字回显），分类下拉覆盖 19 类。

### 校验

- 全量回归：typecheck / vitest 84 例 / lint / cargo fmt / clippy / cargo test 79 例全绿；模板 JSON 结构校验 + 药材名称交叉匹配 0 缺口。

---

## [1.8.3] - 2026-10-03 — Release 工作流补 GITHUB_TOKEN 写权限

### 修复

- **创建 GitHub Release 403** — 1.8.2 修好产物路径后，流水线推进到「创建 GitHub Release」一步失败：新仓库默认 GITHUB_TOKEN 只读，`softprops/action-gh-release` 需要 `contents: write`。在 job 级补 `permissions: contents: write`。

---

## [1.8.2] - 2026-10-03 — Release 工作流修复（产物路径错误，首次全自动发布）

### 修复（重要）

- **Release 工作流自引入以来从未跑通过** — SHA256 校验步骤起全部引用 `src-tauri/target/release/...`，而 Tauri 2 在 Windows 上实际输出到 `src-tauri/target/x86_64-pc-windows-msvc/release/...`（与本地 `release.mjs` 一致）；GitHub Actions 的 pwsh 默认 `$ErrorActionPreference='stop'`，`Get-ChildItem` 打开不存在目录即终止。这就是 v1.8.0/v1.8.1 及更早所有 Release 运行在同一构建成功后挂掉、v1.7.0 只能网页手动发布的原因。现全量改为 triple 路径（签名/校验/验证/上传/GitHub Release/Gitee 同步共 11 处）。
- **侧车编码** — CI 生成 .sha256 用 `-Encoding ascii` 会把中文文件名写成问号，updater 校验链退化；改 `-Encoding utf8`。

---

## [1.8.1] - 2026-10-03 — CI 修复（组件测试超时 / actions 弃用告警）

### 修复

- **CI 组件测试超时（test job exit 1）** — vitest 默认单测上限 5s，jsdom + antd 渲染的组件用例在 CI Windows runner 上耗时约为开发机 2~3 倍，开处方/库存两个用例越线超时。`vitest.config.ts` 全局 `testTimeout/hookTimeout` 提升至 30s（仅为上限，快速用例不受影响），本机 84 例全绿。
- **GitHub Actions Node 20 弃用告警** — `actions/checkout`、`actions/setup-node` 升 v4→v5，CI/Release 工作流 Node 运行时 20→22 LTS。

---

## [1.8.0] - 2026-10-03 — 处方-患者强关联（外键）+ 开处方页满高布局 + 组件测试

### 新增

- **处方与患者档案外键关联（迁移 012）** — 此前处方仅按 `patient_name` 弱关联，客户改名后历史处方归档与患者统计随之漂移。现新增可空 `patient_id` 外键（`REFERENCES patients(id)`，连接已启用 `PRAGMA foreign_keys=ON`）：保存处方时姓名唯一匹配患者档案则写入关联（服务端校验存在性，防悬挂外键）；患者统计/处方历史查询按 `patient_id` 强关联 + 姓名兜底匹配未关联的历史数据；**客户改名自动同步其名下已关联处方的姓名快照**（未关联的历史处方保留就诊时点姓名，属准确快照不改写）；删除患者的关联检查同时覆盖 id 与姓名两个维度。
- **迁移 012 历史数据回填** — 姓名能唯一匹配患者档案的历史处方自动补 `patient_id`；重名或无档案的保持 NULL 继续按姓名关联，避免错误归档。
- **组件测试基建** — 引入 @testing-library/react + jsdom（vitest 按文件用 `@vitest-environment jsdom` 声明，纯逻辑测试保持 node 环境），新增关键商业流程测试 5 例：开处方保存携带 patient_id 关联 / 重名患者不建立关联（保持姓名关联）/ 库存不足拦截提交 / 盘点弹窗以正确参数调用 adjustStock / 库存数据渲染。全部测试 84 例（原 79 + 新 5）。

### 优化

- **开处方页满高布局去魔法数字** — `.prescription-layout` 原用 `height: calc(100vh - 116px)`（116 为头部与内边距凑数，头部高度一变即悄悄破），现随 1.7.1 的视口锁定布局改为 `height: 100%` flex 链，与顶栏/内边距彻底解耦；页面切换动画对满高页面改用纯淡入（无位移，避免内容区底部瞬时溢出），普通页面 fadeInUp 提速至 0.2s。
- **仓库卫生** — 本地工具目录 `.v2c/` 加入 .gitignore；react-router 升至 6.x 线最新 6.30.6（吸收 6.x 全部安全修复）。npm audit 余下 2 条 moderate 告警的完整修复需升 react-router 7（破坏性迁移）：分别涉及 SSR hydration 反序列化注入与本应用不存在的未受信外链导航场景，本地桌面 WebView + HashRouter 架构下均不可达，v7 迁移列为后续计划。

---

## [1.7.1] - 2026-10-03 — 布局滚动修复（侧栏跟随滚动 / 切页跳变）

### 修复

- **上下滚动时左侧边栏跟着滚动** — 根因是外层 `Layout` 只设了 `minHeight: 100vh`，页面内容超过视口时整个文档在 body 上滚动，侧栏随之滚走。现改为 `height: 100vh + overflow: hidden` 锁定视口，滚动收敛到 Content 内部，侧栏与顶栏保持固定。
- **切页时闪烁一下然后变宽** — 三处叠加：① body 滚动条随页面内容高度出现/消失，内容区宽度跳变 6px，现以 `scrollbar-gutter: stable` 预留滚动条槽位消除跳变；② body 滚动位置跨页面残留，切页后停在上一次的滚动位置产生跳动感，现路由切换时内容区自动回到顶部；③ 折叠/展开侧栏时侧栏无 `overflow: hidden`，208px 宽的菜单文本从 64px 窄栏中溢出闪现，现裁剪于侧栏内。
- **矮窗口下侧栏菜单不可达** — 布局锁定视口后，菜单超出视口高度时尾部菜单项（如「系统设置」）会被裁掉。现 logo 固定、菜单区域在侧栏内独立滚动，任何窗口高度下全部菜单可达。

---

## [1.7.0] - 2026-10-02 — 全部表格响应式列（适配高 DPI 缩放）

### 修复（重要）

- **高 DPI 缩放下所有列表页横向溢出** — 系统缩放 150%/175%/200% 时 CSS 视口宽度只有物理像素的 1/1.5~1/2（1920 屏 → 960~1287 CSS px），固定列宽表格必然溢出，且用户实际窗口比开发测试用的 1366 更窄。四大列表页（库存/药材/处方历史/客户管理）全部接入 `Grid.useBreakpoint` 响应式列：按视口断点分级显示/隐藏低优先列，隐藏字段自动下沉到行展开（信息零丢失）；`scroll.x` 随断点联动。
- 实测矩阵：四页 × 四档宽度（1366/1287/1103/960，对应无缩放~200% 缩放）**16 项全部 0 横向溢出**。
- 各断点档位：
  - 库存：基础（药材/效期/库存量/操作）→ ≥992 +分类 → ≥1200 +批次号/最低库存/批次价值 → ≥1600 +单价
  - 药材：基础（名称别名/分类/性味/功效/操作）→ ≥1200 +用量/库存量 → ≥1600 +最低库存
  - 处方历史：基础（患者/时间/诊断/金额/操作）→ ≥992 +性别/年龄 → ≥1200 +处方号 → ≥1600 +开方人
  - 客户：基础（姓名/性别/年龄/电话/操作）→ ≥1200 +过敏史 → ≥1600 +建档日期

---

## [1.6.4] - 2026-10-02 — 修复库存管理页残留 14px 横向滚动

### 修复

- **库存管理页仍有 14px 横向滚动** — 1.6.3 的列宽合计（1005）漏算了行展开图标列的 48px，导致 1366 宽度下仍溢出 14px。精修列宽回收 39px（药材 130→118 加 ellipsis、批次号 110→104、单价 90→86、批次价值 105→100、操作 170→158），scroll.x → 966；实测 overflowPx = 0，无横向滚动条。

---

## [1.6.3] - 2026-10-02 — 三大列表页横向溢出优化（同药材管理页方案）

延续 1.6.2 的方案，把"1366 宽度下需横向滚动"的其余三个列表页一并优化：

- **库存管理页** — 备注列下沉到行展开（多数批次无备注）；操作列 4 个文字按钮改图标 + Tooltip（入库/出库/历史/盘点）；批次号列宽收紧；scroll.x 1400 → 1005，**1366 宽度下无横向滚动**
- **处方历史页** — 操作列 5 个文字按钮改图标 + Tooltip（详情/复制/打印/导出PDF/删除）；scroll.x 1210 → 990，无横向滚动
- **客户管理页** — 地址/既往病史/备注下沉到行展开；建档日期只显示日期；操作列图标化；scroll.x 1180 → 780，无横向滚动

所有页面的删除/还原等危险操作保留二次确认；悬停图标有功能 Tooltip。

---

## [1.6.2] - 2026-10-02 — 药材管理页布局优化（解决页面过长）

### 优化

- **主表精简，1366 宽度下无横向滚动** — 原表格 10 列需横向滚动才能看到库存量与操作列；现主表保留「名称/别名（两行合并）、分类、性味、功效、用量、库存量、最低库存、操作」8 列（scroll.x 1240 → 900）
- **长文本下沉到行展开** — 归经/主治/用法/禁忌移入行展开区（禁忌红色标注，span 自适应），点击行首 + 展开查看；信息不丢失，主表干净
- **操作列图标化** — 详情/编辑/删除改为图标按钮 + Tooltip（200 → 130px）
- **详情抽屉双列化** — 短字段双列排布、长文本（功效/主治/禁忌/备注）通栏，抽屉高度约减半

---

## [1.6.1] - 2026-10-01 — 修复打包版样式全部丢失

### 修复

- **打包版 antd 样式全部失效**（严重）— 安装版/便携版运行时界面退化为无样式 DOM（菜单变裸链接、按钮无样式），dev 模式与浏览器访问正常。
  根因：Tauri 打包时会改写 CSP、向 `style-src` 追加 nonce；按 CSP 规范，**nonce 一旦存在 `'unsafe-inline'` 即被浏览器忽略**，导致 antd cssinjs 运行时注入的无 nonce `<style>` 全部被拦截。dev 模式与 `vite preview`（普通浏览器）不经过 Tauri 的 CSP 改写，因此只有打包版暴露。
  修复：`tauri.conf.json` 增加 `"dangerousDisableAssetCspModification": ["style-src"]`，仅对 `style-src` 关闭 Tauri 的 CSP 改写（`'unsafe-inline'` 按配置原样生效）；`script-src` 的 nonce 防护保持不变。
- 定位方法备忘：`vite preview`（生产构建 + 普通浏览器）渲染正常 → 排除前端问题；只有 Tauri 壳内异常 → 锁定 CSP 改写行为。

---

## [1.6.0] - 2026-10-01 — 视觉改版：现代工作台设计语言

### 视觉改版（UI / 配色 / 布局）

- **设计令牌全面现代化** — 背景从宣纸暖沙改为中性灰画布（`#F6F7F9`）、文字改 slate 层次（`#0F172A`/`#475569`/`#94A3B8`）、品牌色从深草本绿升级为翡翠绿（浅色 `#059669` / 深色 `#34D399`），语义色对齐 Tailwind 基线；圆角 10/14、低透明度分层软阴影
- **浅色侧栏 + 品牌色选中药丸** — 侧栏从深绿改为白底浅色侧栏，选中态为主色淡底药丸（主流工作台风格），弃用左侧强调条；深色模式侧栏为中性深灰蓝（`#151B23`）
- **字体栈现代化** — 标题弃用宋体（Songti/SimSun），全站统一现代无衬线栈（system-ui + PingFang SC / HarmonyOS Sans SC / MiSans / Microsoft YaHei UI）
- **今日概览横幅** — 翡翠渐变 + 白色数字（弃用金色数字），表格数字等宽对齐
- **深色模式同步** — 中性深灰蓝底（GitHub-dark 风 `#0D1117` 系）+ 亮翡翠品牌色；库存预警行高亮、主按钮对比度（`#047857`，WCAG AA）同步新色板
- **antd 主题令牌对齐** — ConfigProvider light/dark 两套 token 与 CSS 变量一致（Menu/Table/Card/Layout 全量）

### 图标重设计

- 「悬壶本草 · 现代版」— 大圆角方圆（squircle）翡翠渐变底 + 白色几何药葫芦剪影 + 低饱和浅翡翠叶；弃用金色弧线与朱砂口（主流应用图标趋势：单一主色 + 强剪影）
- PNG（32/128/256）/ ICO（7 尺寸）/ SVG 全部重新生成；生成脚本设计说明同步更新

### 其他

- 首屏骨架屏配色同步新设计（白色侧栏 + slate 线条）

---

## [1.5.0] - 2026-10-01 — 每日自动备份 + Excel 导入 + 工具链现代化

### 新功能

- **启动时自动每日备份**（[src-tauri/src/backup.rs](src-tauri/src/backup.rs)）— 每天首次启动若当天无任何备份（手动或自动）则静默创建 `medicine_system_auto_*` 备份；仅自动备份参与保留策略（保留最近 14 份），手动备份永不清理；备份核心逻辑提取为 `create_backup_file` 供命令与启动共用
- **Excel (.xlsx) 批量导入** — 批量导入页支持 `.csv` / `.xlsx` 双格式（read-excel-file 解析首个工作表，动态 import 按需加载），与 CSV 共用 `recordsFromRows` 行转换
- **首屏骨架屏** — index.html 内联宣纸色骨架（纯 CSS），JS 加载期间消除 WebView 白屏，React 提交首帧后淡出移除
- **自动创建发行版**（[scripts/release.mjs](scripts/release.mjs)）— `npm run release` 一键发布：预检（master/工作区干净/版本高于线上）→ 构建 → 生成 SHA256 侧车 → 推 tag（Gitee + GitHub 双推）→ 调 Gitee API 创建 Release 并上传全部产物；支持 `--dry-run`、`--skip-build`、`--force`。CI 侧 release.yml 补「同步发布到 Gitee」步骤

### 工具链升级（批次 1 + 批次 2）

- **React 18.3 → 19.3**：引入 `@ant-design/v5-patch-for-react-19` 兼容补丁（升 antd 6 后移除）；浏览器实测看板/Modal/开处方交互正常
- **Vite 5 → 7.3.6** + `@vitejs/plugin-react` 5.2；**Vitest 2 → 4.1**（79 测试无改动全过）
- **TypeScript 5.5 → 6.0.3**：移除弃用的 `baseUrl`（paths 改相对映射）；语言基线 ES2020 → ES2022（WebView2 常青内核全量支持）
- package.json 增加 `engines.node >= 20.19`

### 文档与工程

- **docs/ARCHITECTURE.md**：架构总览（数据流/关键机制/测试地图/commands.rs 拆分预案）
- **docs/技术栈评估.md**：纵向升级路径（批次 1/2 已完成，antd 6 待批次 3）
- **docs/技术栈横向对比.md**：六候选栈 × 八维度决策矩阵，判词为表单表格型负载下横向迁移性价比为负
- **docs/软著申请指南.md + docs/用户操作手册.md + npm run copyright**：软著登记材料三件套（源程序鉴别材料 60 页自动生成，当前 19,407 行）
- **CI 代码签名预留**：release.yml 可选签名步骤（Secrets 配置 `WINDOWS_CERT_PFX`/`WINDOWS_CERT_PWD` 即启用）
- `.gitattributes` 统一行尾（仓库 LF / bat CRLF）；`.mimosa/` 钩子状态目录入 ignore

### 测试

- 后端 79 个测试（新增备份往返/当日判定/保留策略 3 个）
- 前端 79 个测试（新增 recordsFromRows 行转换 4 个）
- 工具链升级后全量护航：typecheck / vitest / build / lint / dev 冒烟通过

---

## [1.4.0] - 2026-09-24 — 数据正确性修复 + 安全加固 + UI/商业功能完善

### 数据正确性修复（重要）

- **删除处方双重回扣库存**（[src-tauri/src/commands.rs](src-tauri/src/commands.rs)）— 同一药材在同一处方出现多行时，删除处方可把库存回扣两倍（批次扣减明细按"处方+药材"聚合，而删除逻辑逐明细行循环）。提取 `restore_prescription_stock` 统一入口并按药材去重，附回归测试
- **删除处方时回扣量静默丢失** — 原批次已删且该药材无任何批次时，新数据回扣路径不入库仅写历史；现与老数据路径一致，自动创建"退库恢复"批次接住回扣量
- **时区口径统一** — `created_at` 以 UTC 存储，但"今日开方数/营收/7 天趋势/销售统计/历史筛选"此前按 UTC 日期比较，每天 0-8 点开的处方向前错一天；统一为本地日期口径（`date(created_at,'localtime')`），列表筛选改为半开区间直接比较 `created_at`（同时修复日期函数包列导致的索引失效）
- **效期/生产日期入口校验**（`validate_ymd`）— 录入 "2026/9/1" 之类格式会静默导致 FEFO 排序错乱、效期预警漏报，现于入库入口拒绝；同批次合并入库时重新填写的效期以新值覆盖（COALESCE 保留未填项），不再静默丢弃
- **CSV 数值解析拒绝 inf/NaN** — `parse_f64_or` 过滤非有限值，避免污染 SUM 统计或绑定为 NULL
- **批量导入零数量不再建空批次** — 已存在药材导入数量 ≤0 时跳过建批与历史写入，避免零数量批次污染库存列表
- **看板低库存计数与列表聚合口径统一**（medicine_id+name+unit）
- **效期预警日期口径** — `list_expiring_batches` 改用本地日期（与前端 dayjs 一致）

### 安全加固

- **更新包 SHA256 完整性校验** — Release 工作流自动生成 `.sha256` 侧车文件，客户端检查更新时解析（`UpdateInfo.checksum`），下载后校验不一致即删除文件；旧版 Release 无侧车文件时回退纯大小校验
- **更新下载源白名单**（`validate_download_url`）— 仅允许 https + gitee.com（含 userinfo 混淆绕过防护），封死"renderer 被注入后借 IPC 拉取任意 URL"链路
- **安装程序路径校验**（`validate_install_path`）— `install_update` 仅允许执行应用下载目录内的 .exe（canonicalize 防路径伪造）
- **删除备份路径校验升级** — `delete_backup` 与 `restore_backup` 一致使用 canonicalize 归属校验（原父子目录名比较可被 `C:\任意\backups\x.db` 绕过）
- **恢复备份后补跑迁移** — 恢复旧版本备份后立即幂等执行 `run_migrations`，避免该会话内所有 SQL 因缺表失败；替换 .db 文件时清理残留 `-wal`/`-shm` 防止误回放旧 WAL 损坏数据
- **CSV 公式注入防护（前后端）** — `=`/`+`/`@`/`-`（非数字）开头字段前置单引号，负数不误伤；前端 `escapeCsvField` 与后端 `sanitize_csv_formula` 对齐

### 新功能（商业标准）

- **未保存处方拦截** — 开方有内容时按 `Ctrl+1~9` 切页弹确认框（`unsavedGuard` 脏标记），杜绝误触快捷键丢失已录入处方
- **备份提醒** — 启动时检测最近备份超 7 天或从未备份，弹窗引导至设置页
- **帮助/关于弹窗**（F1）— 品牌标识 + 版本号 + "数据存储于本机"说明 + 快捷键表
- **浏览器演示模式**（[src/mocks/tauriMock.ts](src/mocks/tauriMock.ts)）— 非 Tauri 环境拦截 invoke 返回拟真内存数据（36 味药材/8 患者/47 处方），UI 开发与演示不依赖 Rust 后端；Tauri 窗口内永不生效，生产构建为独立 chunk 不加载
- **下载状态跨页恢复** — 更新包下载中切换页面再返回，可恢复"下载完成"路径与后台下载提示
- **处方历史 500 条上限提示** — 达到上限时明确告知汇总与导出仅覆盖当前 500 条
- **设置页操作日志日期范围筛选**（后端半开区间参数已支持，前端补齐 RangePicker）
- **客户管理新增过敏史患者统计卡**

### UI 改进

- **深色模式修复** — 主按钮对比度提升到 WCAG AA（#3A7A52）；修复 EmptyState/模板选择器/更新日志/患者消费统计等处硬编码深色文字导致"深底深字"不可见
- **搜索列表防闪烁收窄** — 移除全局 `placeholderData`（切换患者/药材/统计区间时会短暂显示上一实体数据），仅 History/MedicineList/Patients 三个搜索列表显式使用 `keepPreviousData`
- **缓存失效补齐** — 开方/删处方/出入库/导入后补齐 patient-prescriptions、patient-statistics、statistics、expiring-batches、inventory-history 失效（此前最长错 2 分钟）
- **CSV 解析器支持引号内换行**（RFC 4180）— 此前"导出再回导"会把功效/主治等多行字段裂成多条脏记录，重写行拆分器并附往返测试
- **开方页** — 开方日期控件去掉时间显示；药材搜索缓存 key 与药材页统一（共用缓存）；方剂模板药材改走 `fetchQuery` 命中缓存
- **药材列表** — 复用 `aggregateInventory` 统一聚合口径，库存单位不再硬编码 "g"；导入文件名 UTC 日期改本地

### 工程化

- **CI/Release 工作流修复** — 此前路径指向不存在的 `tauri_app/` 目录完全失效，重写为根目录结构并加并发取消；Release 新增 SHA256 生成步骤
- **版本同步脚本正则修复** — `DisplayVersion` 正则从未匹配（注册表卸载项停在 0.3.13），已修复
- **迁移 010/011** — 补 `prescriptions.patient_name`、`operation_logs.operation_type/created_at` 索引；清理 001 遗留的 `data_version` 死表
- **删除 installer.iss**（Python 旧版遗留 Inno Setup 脚本，实际打包走 NSIS）
- `cargo fmt` 全库格式化、clippy 警告清零（CI `-D warnings` 门禁可通过）；新增 `typecheck` 脚本；tsconfig.node.json 覆盖 vitest 配置；.gitignore 补齐本地工具目录

### 测试

- 前端：75 个测试全部通过（新增 CSV 引号换行/公式注入/往返测试），TypeScript 0 错误，ESLint 0 错误
- 后端：76 个测试全部通过（新增双重回扣回归、SHA256 解析、URL 白名单、日期校验、公式注入防护测试）

---

## [1.3.0] - 2026-08-06 — 性能调优 + 全局快捷键 + 主题切换 + 功能扩展

### 性能优化

- **SQLite 连接级调优**（[src-tauri/src/db.rs](src-tauri/src/db.rs)）— 新增 `temp_store=MEMORY`（临时表/排序走内存，加速 GROUP BY / ORDER BY）与 `mmap_size=128MB`（内存映射读取，减少系统调用）两项 PRAGMA；抽取 `new()` / `reopen()` 重复的 PRAGMA 配置为共享常量 `CONNECTION_PRAGMAS`，消除两处配置漂移风险
- **渲染优化** — `MainLayout` 菜单项构建改用 `useMemo` 避免每次渲染重建；主题配置保持模块级常量，不触发 ConfigProvider 主题重算

### 新功能

- **全局快捷键系统** — `Ctrl+1~9` 快速切换页面（按菜单顺序）、`F1` 弹出快捷键帮助 Modal、开处方页 `Ctrl+S` 保存处方（防重入守卫 + 模态框打开时不触发 + 拦截浏览器默认保存行为）；顶栏新增快捷键帮助入口按钮，纯 React 实现零新增依赖（ROADMAP 全局快捷键 + 帮助对话框）
- **深浅主题切换**（ROADMAP 主题切换）— 新增 [ThemeContext](src/theme/ThemeContext.tsx)，顶栏灯泡按钮一键切换；深色模式基于 antd `darkAlgorithm` + [global.css](src/styles/global.css) CSS 变量覆盖，保持墨绿+草本绿+朱砂品牌风格；`localStorage` 持久化重启后保持；库存预警行高亮同步深色适配
- **方剂模板扩充 32 → 53 张**（ROADMAP 更多方剂模板）— 新增十全大补汤、当归补血汤、炙甘草汤、小柴胡汤、大柴胡汤、苓桂术甘汤、真武汤、二妙散、麻杏石甘汤、九味羌活汤、香苏散、定喘汤、苏子降气汤、泻白散、青蒿鳖甲汤、四妙勇安汤、半夏厚朴汤、柴胡疏肝散、越鞠丸、桃红四物汤、酸枣仁汤共 21 张经典方剂；全部药材经脚本校验与 400 味数据库精确匹配，应用模板时不会出现「未找到」提示
- **数据导入导出统一入口**（ROADMAP 数据迁移向导精简版）— 设置页新增「数据导入导出」卡片：前往批量导入、下载导入模板（含样本数据）、导出全量药材 CSV（后端生成含完整字段），打通「模板下载 → 批量导入 → 全量导出」数据迁移闭环

### UI 改进

- **首页看板** — 页头新增手动刷新按钮；四张统计卡可点击跳转关联页面（带 Tooltip 提示与键盘可达性）
- **处方历史** — 新增日期快捷预设（今天 / 近 7 天 / 本月 / 近 3 月）与 RangePicker 联动；双击表格行打开详情；汇总统计卡片化并增加加载态
- **销售统计** — 修复初始区间与快捷选中态不一致的缺陷（初始范围改为与「本月」高亮匹配）
- **客户管理** — 联系电话新增格式校验（手机 / 座机 / 400，非必填不拦截空值）
- **统计卡视觉统一** — 患者/库存页各自的 `Card + Statistic`（含硬编码颜色）统一替换为复用组件 [StatCard](src/components/StatCard.tsx)，四页风格一致且深浅主题自动适配；StatCard 新增 `onClick` 可点击能力
- **TrendChart 深色适配** — SVG 网格线/刻度/图例/数据点全部改用 CSS 变量（inline style 使 `var()` 生效），趋势图折线颜色改为 `var(--accent-color)` / `var(--primary-color)`；清理处方页、库存页硬编码颜色

### 测试

- 前端：67 个测试全部通过，TypeScript 0 错误，ESLint 0 错误
- 后端：70 个测试，`cargo test --lib` 全部通过

---

## [1.2.0] - 2026-08-02 — 健壮性增强 + 错误 UI 完善

### 健壮性修复

- **配伍禁忌双向匹配**（[src-tauri/src/compatibility.rs](src-tauri/src/compatibility.rs)）— 新增白芍/赤芍/党参/西洋参/太子参与藜芦的禁忌对，以及乌头/川乌/草乌/附子与川贝/浙贝的禁忌对共 13 条；实现双向名称匹配逻辑，解决"白芍"不触发"藜芦"禁忌的用药安全隐患
- **数据库 Mutex 中毒恢复**（[src-tauri/src/db.rs](src-tauri/src/db.rs)）— `lock()` 方法遇到 poisoned Mutex 时强制取出 guard，避免单次 panic 雪崩为整个会话数据库不可用
- **处方总金额服务端重算**（[src-tauri/src/commands.rs](src-tauri/src/commands.rs)）— `create_prescription` 不再信任客户端传入的 `total_amount`，改为服务端按 `quantity * price` 重算总金额与明细金额，确保财务数据完整性
- **更新下载完整性校验**（[src-tauri/src/updater.rs](src-tauri/src/updater.rs)）— 下载完成后断言字节数等于 API 返回的 `file_size`，不一致则删除文件并报错，防止安装截断损坏的安装包
- **下载并发保护** — `AtomicBool` 防止静默下载与手动下载同时写同一文件导致损坏
- **单 chunk 读超时** — 60 秒无数据中断下载，避免网络卡死导致永久挂起
- **applyTemplate 错误处理**（[src/pages/Prescription.tsx](src/pages/Prescription.tsx)）— 添加 try/catch 防止方剂模板加载失败时静默失败

### 错误 UI 完善

- **6 个页面统一查询错误提示** — Inventory / History / MedicineList / Patients / Prescription / Settings 页面所有 `useQuery` 调用均接入 `QueryErrorAlert` 组件，查询失败时展示错误信息 + 重试按钮，替代原先的静默空状态
  - Prescription 页辅助查询（患者档案/药材库/库存）失败时展示降级提示，不阻塞开方流程
  - Patients 详情 Drawer 的处方历史与消费统计查询独立错误处理

### 测试修复

- **inventory.test.ts 日期 mock** — 改用 vitest fake timers（`vi.useFakeTimers` + `vi.setSystemTime`）替代手动 `Date.now` 覆盖，确保测试结果不受系统时间影响

---

## [1.1.0] - 2026-07-28 — PDF 导出 + CI 自动构建

### 新功能

- **处方 PDF 导出**（用户高频需求）— 处方历史页表格操作列与详情面板均新增「导出PDF」按钮
  - 技术方案：复用 `generate_prescription_html` 后端命令生成处方 HTML → 前端 `exportHtmlAsPdf` 工具函数通过 iframe + `window.print()` 触发系统打印对话框 → 用户选择「Microsoft Print to PDF」作为打印机即可保存 PDF 文件
  - 设计考量：Rust `printpdf` 库内置字体不支持中文字形，嵌入中文字体会使安装包体积增加 5-15 MB（违反 3 MB 目标）。WebView2 原生支持中文渲染，通过打印对话框转 PDF 是中文处方最佳方案，零额外依赖
  - 新增前端工具函数 `exportHtmlAsPdf`（[src/utils/print.ts](src/utils/print.ts)）
  - 操作列宽度从 230px 扩展到 290px，表格 scroll.x 从 1150 扩展到 1210

### 工程化

- **新增 GitHub Actions CI 工作流**（[.github/workflows/ci.yml](.github/workflows/ci.yml)）— push 到 main/master 或 PR 时触发，包含 TypeScript 类型检查、ESLint、Vitest 前端测试、Rust fmt/clippy 检查、cargo test 后端测试
- **新增 GitHub Actions Release 工作流**（[.github/workflows/release.yml](.github/workflows/release.yml)）— `tag v*` 触发，Windows MSVC 环境构建 NSIS 安装包 + 便携 EXE，自动创建 GitHub Release 并上传产物。对应 ROADMAP.md P0 项「Tauri 版 CI Release 工作流」
- 两套工作流分离：ci.yml 跑测试（push 分支/PR 触发），release.yml 跑构建（tag 触发），规避 GitHub Actions 同一 push 事件不能同时使用 branches 与 tags 过滤器的限制

---

## [1.0.0] - 2026-07-28 — 里程碑版本

### 战略调整

- **Tauri 版定位为生产主推版本**：功能完成度达到 1.0 标准（400 味药材 / 32 张方剂模板 / FEFO 跨批次出库 / 过敏史冲突检测 / SVG 销售趋势图 / CSP 安全加固 / 129 个测试）
- **Python 版同步进入维护模式**：仅保留重大 Bug 修复与安全补丁，不再新增功能。所有新功能（PDF 导出、代码签名、更多方剂模板等）只在 Tauri 版实现
- 项目根 README 重新定位：Tauri 版置顶为主推，Python 版标注 Legacy / 维护模式
- 新增 [v1.0.0 路线图](docs/ROADMAP.md) — 列出 1.x 系列后续迭代计划

### 文档

- 新增《中药材销售管理系统 用户操作手册》（`docs/用户操作手册.md`，1063 行）— 覆盖安装、9 大功能模块操作说明、快捷键、12 个常见问题，满足软件著作权申请的文档要求

### 版本号说明

- 从 0.3.x 直接跃升到 1.0.0，标志产品已具备生产可用状态
- 主版本号 1 表示 API 与数据 schema 稳定，后续 1.x 向后兼容
- 与 Python 版（v5.2.0，维护模式）解耦，两版版本号不再保持同步

---

## [0.3.16] - 2026-07-28

### 文档

- **新增用户操作手册**（软著申请材料）— 项目根目录新增 `docs/用户操作手册.md`（1063 行），覆盖软件概述、运行环境、安装与卸载、首次启动、9 大功能模块操作说明（首页概览/药材管理/开处方/客户管理/库存管理/处方历史/销售统计/批量导入/系统设置）、完整快捷键表、12 个常见问题与技术支持。手册同时适用 Python 版与 Tauri 版，满足软件著作权申请的文档要求

---

## [0.3.15] - 2026-07-25

### 重构

- **`templateService` 类型逃逸收窄**（代码质量）— 用类型守卫 `isTemplatesArray` 替代 `as unknown as PrescriptionTemplate[]` 强制断言，让 JSON 数据形状在运行时得到校验；删除不再使用的 `TemplatesFile` interface。避免模板文件结构变更时静默传入脏数据
- **删除后端死代码**（代码卫生）— 移除 `DataVersion` struct（全仓库 0 引用，仅定义未使用）与 `check_against_existing` 函数（"逐味添加"场景的设计预留，从未接入生产路径；前端已通过 `checkCompatibility` 全量校验配伍禁忌）及其单元测试。消除 2 处 `#[allow(dead_code)]` 抑制，让编译器重新成为未使用代码的有效防线

### 测试

- **`utils/inventory.test.ts` 新增 14 个测试**（测试覆盖空白填补）— 覆盖 `aggregateInventory`（空列表/单条/多批次聚合/minStock 取最小值/首批次 price-unit 口径/多药材独立聚合/字段缺失回退）与 `expiryStatus`（无日期/无效日期/已过期/今天当天/近效期窗口边界/远期 ok）两个核心库存工具函数。通过 mock `Date.now` 锁定"今天"避免跨日测试失败
- **测试结果**：前端 53 → 67 个测试（+14），TypeScript 0 错误，ESLint 0 错误
- **后端**：62 个测试（-1，删除 `test_check_against_existing_with_conflict`；0.3.14 的 +1 fallback 测试仍在），`cargo test --lib` 全部通过

---

## [0.3.14] - 2026-07-25

### 重构

- **`delete_prescription` 长函数拆分**（代码质量）— 将 132 行、6 层嵌套的 `delete_prescription` 拆分为 7 个聚焦的私有函数：`fetch_prescription_items` / `fetch_batch_deductions`（查询）、`find_fallback_batch_id` / `batch_exists`（批次定位）、`restore_stock_to_batch` / `insert_refund_history`（写库存与历史）、`restore_old_data_stock` / `restore_new_data_stock`（两条回扣路径）。主函数降至 ~30 行、最深 2 层，可读性与可测试性显著提升
- **版本号 SSOT 统一**（架构）— 新建 `src/constants/version.ts` 从 `package.json` 派生 `APP_VERSION`，新建 `scripts/sync-version.mjs` 自动同步版本号到 `Cargo.toml` / `install.bat` / `distrib/install.bat`。移除 `MainLayout.tsx` / `Settings.tsx` 中硬编码的 `CURRENT_VERSION` 常量与 `tauri.conf.json` 的 `version` 字段（Tauri 2 回退到 `Cargo.toml`），消除 8 处版本号手动维护风险
- **CSV 导出重复消除**（代码质量）— 新建 `src/hooks/useCsvExport.ts` 封装 `rowsToCsv` + `saveTextToDownloads` + 时间戳生成 + 用户提示，统一 `History` / `Statistics` / `Patients` / `MedicineList` / `Inventory` 五处导出逻辑。修复 `History.tsx` 用 `Blob` 下载绕过下载目录、`Inventory.tsx` 行分隔符 `\n` 与其它页 `\r\n` 不一致两处缺陷
- **Hook 逆向依赖修复**（架构）— 新建 `src/constants/prescription.ts` 下沉 `PRESCRIPTION_COPY_KEY` 常量，消除 `useCopyToPrescription.ts` → `History.tsx` 的逆向依赖，符合依赖倒置原则

### 测试

- **命令层可测试性提升** — 改写 `test_delete_prescription_restores_stock` 与 `test_cross_batch_prescription_delete_restores_each_batch` 两个测试，从"复制粘贴 SQL 重新实现删除逻辑"改为调用真实 helper（`fetch_prescription_items` / `restore_old_data_stock` / `restore_new_data_stock`），让测试验证真实代码路径而非副本。新增 `test_restore_new_data_stock_falls_back_when_batch_deleted` 覆盖原批次已删的 fallback 边界
- **测试魔法数字消除** — `db.rs` 提取 `EXPECTED_MEDICINE_COUNT` 常量（300+19+81）替代硬编码 400；`format.test.ts` 提取 `KB` / `MB` 常量替代 `1024` / `1024*1024` / `1536` / `1572864` 等不透明字面量

### 测试结果

- 前端：53 个测试（不变），TypeScript 0 错误，ESLint 0 错误
- 后端：62 → 63 个测试（+1 个 fallback 边界测试）

---

## [0.3.13] - 2026-07-25

### 新增

- **今日概览横幅**（Dashboard）— 首页顶部新增深绿渐变横幅，突出展示当日开方数与销售收入（金色数字），后端 `get_dashboard_data` 新增 `today_prescription_count` / `today_revenue` 字段，按本地日期 `date(created_at) = date('now', 'localtime')` 匹配，让经营者一进系统就知道今日业绩
- **统计报表 CSV 导出**（Statistics）— 销售统计页新增「导出 CSV」按钮，导出含汇总信息头（统计区间/处方数/销售总额/药材味数/客单价）+ 每日趋势明细 + 热销药材 TOP 10 的完整报表，便于汇报或外部分析
- **患者档案 CSV 导出**（Patients）— 客户管理页新增「导出 CSV」按钮，导出患者基本信息（姓名/性别/年龄/电话/过敏史/地址/既往病史/备注/建档日期），便于备份或外部统计
- **药材库 CSV 导出**（MedicineList）— 药材管理页新增「导出 CSV」按钮，导出完整药材字段（名称/别名/分类/性味/归经/功效/主治/用法/用量/禁忌/备注），便于库备份或外部维护

### 测试

- 前端：53 个测试（不变），TypeScript 0 错误，ESLint 0 错误
- 后端：62 个测试（不变，新增 today 查询未单独写测试，依赖现有 schema 与聚合逻辑）

---

## [0.3.12] - 2026-07-25

### 新增

- **患者过敏史预警**（临床安全）— Prescription 页患者姓名改为 AutoComplete，选中已有患者后自动回填年龄/性别/过敏史；开方时实时校验处方药材与患者过敏史，命中时显示红色"过敏史冲突预警"（区分药材名直接匹配与禁忌字段提及），未命中时显示过敏史提示，避免给过敏患者误开禁忌药材
- **默认剂量解析** — Prescription 页添加药材到处方时，从 `Medicine.dosage` 字段（如"3-9g"）解析推荐起始用量取下限（保守起始剂量，符合 TCM 先小量后加量原则），无法解析时回退 10g，替代原有硬编码默认值
- **查询错误重试按钮** — 新建 `QueryErrorAlert` 组件，Dashboard/Statistics 数据加载失败时显示错误信息 + "重试"按钮，无需刷新整页
- **staleTime 分级缓存** — 按数据更新频率配置缓存：药材/患者 5 分钟、库存/处方历史 1 分钟、看板 30 秒、统计 2 分钟，减少不必要的重复请求

### 优化

- **抽取重复代码**（代码质量）— 新建 `utils/inventory.ts`（aggregateInventory + expiryStatus）、`hooks/useCopyToPrescription.ts`、扩展 `utils/csv.ts`（escapeCsvField + rowsToCsv），替换 History/Patients/Inventory/Prescription 四处重复实现，统一 CSV 转义口径

### 测试

- 前端：53 个测试（+18：allergy 11 + dosage 7），TypeScript 0 错误，ESLint 0 错误
- 后端：62 个测试（不变，本次纯前端改动）

---

## [0.3.11] - 2026-07-25

### 新增

- **销售趋势可视化图表** — Statistics 页每日趋势表格上方新增纯 SVG 折线图（零依赖，不引入 recharts/echarts），双折线展示销售额（朱砂红+面积填充）与处方数（草本绿），支持悬停查看数值、自动刻度、X 轴日期智能间隔，让数据趋势一目了然
- **库存出库库存余量提示** — Inventory 入库/出库 Modal 顶部新增 Alert，显示当前总库存（跨批次合并）与批次余量，出库时为 warning 样式，避免超额出库
- **处方明细库存余量显示** — Prescription 处方明细「药材」列下方显示当前库存余量，库存不足时红色预警（"库存 X · 不足"），无库存时显示"无库存"，开方时一目了然
- **患者详情处方复制入口** — Patients 详情 Drawer 处方历史表格新增「复制」按钮，可一键复制处方到处方页（与 History 页逻辑一致），闭合患者复诊业务流程

### 优化

- **库存表格行背景高亮** — Inventory 表格低库存行橙色背景（#FEF3C7）、零库存行红色背景（#FEE2E2），hover 时加深，一眼识别异常库存
- **FEFO 出库提示增强** — Inventory 出库 Modal 的 FEFO 提示增加 description 说明"若当前批次库存不足，系统将自动扣减最近效期的下一批次"

### 测试

- 前端：35 个测试（不变），TypeScript 0 错误，ESLint 0 错误
- 后端：62 个测试（不变，本次纯前端改动）

---

## [0.3.10] - 2026-07-25

### 新增

- **Dashboard 快捷操作入口** — 首页新增「开处方 / 新增药材 / 库存管理 / 批量导入」四个大尺寸按钮，提升常用操作直达效率
- **Dashboard 最近处方可跳转** — 最近处方表格支持双击行跳转到历史页并自动打开对应处方详情；表格标题栏新增「查看全部」入口
- **Dashboard 低库存「去入库」** — 低库存预警表格每行新增「去入库」按钮，一键跳转到库存管理页
- **药材详情 Drawer** — 药材管理页新增只读详情 Drawer（操作列「详情」按钮或双击表格行打开），展示完整药材信息（性味/归经/功效/主治/用量/禁忌等），避免必须打开编辑 Modal 才能查看
- **备份删除功能** — 后端新增 `delete_backup` 命令（含安全检查：禁止删除当前数据库、仅允许操作 backups 目录），前端 Settings 备份列表新增「删除」按钮，支持清理过期备份
- **库存导出 CSV** — 库存管理页新增「导出 CSV」按钮，导出当前筛选结果（含药材/分类/批次/效期/库存量/单价/批次价值等字段，带 BOM 兼容 Excel）

### 优化

- **Popconfirm 危险操作样式统一** — MedicineList、Patients、Settings（还原/删除备份）的确认对话框统一添加 `okButtonProps={{ danger: true }}`，红色按钮明确提示危险操作
- **Dashboard 表格标题徽章** — 低库存预警表格标题栏显示预警数量 Tag，一目了然
- **History 路由状态消费** — History 页支持接收 `location.state.focusId`，从 Dashboard 跳转后自动定位并打开处方详情，消费后清除 state 避免返回重复触发

### 测试

- 前端：35 个测试（不变），TypeScript 0 错误，ESLint 0 错误
- 后端：62 个测试（不变，新增 delete_backup 命令未单独写测试，因依赖文件系统与 State 不易单测）

---

## [0.3.9] - 2026-07-25

### 修复

- **处方页清空按钮不重置开方日期与 lastCreatedId** — 清空操作仅重置表单与药材列表，开方日期保留旧值、`lastCreatedId` 仍指向上一张已保存处方，可能导致用户误打印。改为同步重置 `createdDate` 为当前时间、`lastCreatedId` 为 null
- **处方页开方日期清空时静默保留旧值** — `DatePicker` 的 `onChange` 使用 `v && setCreatedDate(v)`，用户清空日期后状态不更新，仍提交旧时间。改为 `setCreatedDate(v ?? dayjs())`，清空时回退到当前时间
- **处方复制时未重置 lastCreatedId** — 从历史页复制处方到处方页后，`lastCreatedId` 仍指向原方，可能误导用户打印错处方。`processCopyData` 中显式调用 `setLastCreatedId(null)`
- **处方复制静默覆盖用户工作** — 从历史页复制到处方页时，若当前已有未保存内容（药材或患者姓名），直接覆盖造成数据丢失。新增 `modal.confirm` 确认对话框，用户可选「覆盖」或「取消」
- **处方复制后保存被库存预校验误判** — 复制处方后首次点保存时，`inventory` 可能尚未完成加载，`inventoryMap` 为空导致所有药材被误报库存不足。`handleSubmit` 中检测到 `inventory` 未加载时通过 `queryClient.fetchQuery` 预加载，并基于返回值构建临时 `invMap` 进行校验
- **清空按钮误操作风险** — 「清空」按钮无二次确认，误点会丢失全部输入。改为 `Popconfirm` 二次确认，并在无内容时禁用

### 优化

- **侧边栏支持折叠** — `MainLayout` 的 `Sider` 新增 `collapsible` 折叠能力，顶栏左侧新增折叠按钮（`MenuFoldOutlined`/`MenuUnfoldOutlined`），折叠态宽度 64px、展开 208px，节省横向空间
- **侧边栏菜单分组** — 9 项扁平菜单按业务重组为「首页概览 / 业务（开处方·客户管理·处方历史）/ 数据（药材管理·库存管理·销售统计·批量导入）/ 系统设置」四段，默认展开业务与数据分组，选中项所在分组自动展开
- **Statistics 快捷范围选中态** — 「近 7/30/90 天」按钮原先无选中态，用户无法识别当前范围。改为根据 `quickSelected` 状态切换 `type="primary"`，RangePicker 自定义选择后若匹配快捷范围则同步高亮，否则清除高亮
- **History 表格处方号列固定** — 表格横向滚动时处方号列随之滚走，对照困难。为「处方号」列添加 `fixed: 'left'`，与右侧固定的「操作」列形成两侧固定
- **History 删除确认增强** — `Popconfirm` 增加 `description`（"将回扣库存，此操作不可撤销"）与 `okButtonProps={{ danger: true }}`，明确告知用户删除影响

### 测试

- 前端：35 个测试（不变），TypeScript 0 错误，ESLint 0 错误
- 后端：61 个测试（不变，本次纯前端改动）

---

## [0.3.8] - 2026-07-23

### 新增

- **处方复制/再来一剂** — 处方历史页（History）列表行与详情 Drawer 均新增「复制到处方」按钮，点击后把处方头（患者姓名/年龄/性别/诊断/开方人）与药材明细（药名/数量/单位/单价）写入 `sessionStorage`，跳转到处方页自动预填，开方日期重置为当前时间。复诊高频场景一键带入原方，医生可调整剂量或换药后保存为新处方

### 设计要点

- **跨页面传输用 sessionStorage** — 避免 URL 序列化大量明细项，刷新页面不重复预填（读取后立即清除 key）
- **沿用原方价格** — 复诊常沿用原价，医生可在处方页手动调整单价，符合实际开方习惯
- **不复制 id/prescription_id/batch_id** — 新处方为新行，避免与原方数据混淆
- **导出 `PRESCRIPTION_COPY_KEY` 常量** — History 页导出 key 常量供 Prescription 页导入，避免魔法字符串

### 测试

- 前端：35 个测试（不变），TypeScript 0 错误，ESLint 0 错误
- 后端：61 个测试（不变，本次纯前端改动）

---

## [0.3.7] - 2026-07-23

### 修复

- **严重 Bug：跨批次处方删除回扣错误** — 0.3.5 引入的 FEFO 跨批次扣减存在数据一致性缺陷：`prescription_items.batch_id` 仅记录首个扣减批次，删除处方时整量回扣到该批次，导致后续批次库存永久丢失。新增 `009_prescription_item_batches.sql` 迁移，建立处方明细与批次扣减的关联表，`create_prescription` 写入每批次扣减明细，`delete_prescription` 按明细逐批次精确回扣，老数据（无明细记录）回退为整量回扣到「初始库存」
- **严重 Bug：处方页库存校验取错行** — `Prescription.tsx` 的 `inventoryMap` 直接以 `medicine_id` 为 key 存单行 `Inventory`，一药多批后只保留最后一条批次，导致库存校验与价格取值错误。改为按 `medicine_id` 聚合 `totalQty`，价格/单位取首批次
- **新批次 min_stock 丢失** — `update_stock` 新建批次行时 `min_stock` 硬编码为 0，导致同药材新批次的低库存预警失效。改为从该药材已有任意批次复制 `min_stock`
- **退库历史金额错误** — `delete_prescription` 写入 `inventory_history` 的 `price`/`total_amount` 使用处方明细均价，与原扣减批次价格不一致。改为使用关联表记录的原批次扣减价格
- **批量导入批次号冲突** — `batch_import_medicines` 同一批次时间戳内多行导入会生成相同 `batch_no`，违反联合唯一约束。改为在批次号后追加 `row_no` 区分
- **`distrib/install.bat` 语法错误** — 第 37 行注册卸载信息时 `DisplayVersion` 后缺失分号 `;`，导致 PowerShell 解析失败，卸载入口注册不完整
- **`Prescription.tsx` 非空断言** — `m.id!` 强制断言绕过类型检查，存在运行时风险。改用局部变量 `mid` 配合 early return 实现类型收窄

### 优化

- **处方提交前库存预校验** — `handleSubmit` 新增跨批次总库存检查，库存不足时列出每味药的「需求量 vs 库存量」并阻止提交，避免后端报错回滚
- **`update_stock` 死代码清理** — 移除 `remaining > 0.001` 的冗余校验（`select_batches_fefo` 内部已校验库存充足）
- **`templateService.ts` 类型安全** — 用 `TemplatesFile` 接口替代 `as any`，消除 ESLint `no-explicit-any` 警告

### 测试

- 后端：60 → 61 个测试（+1 个 `test_cross_batch_prescription_delete_restores_each_batch`：验证 B1(30)+B2(50) 处方扣 40 后删除，B1 恢复 30、B2 恢复 50，非整量回扣到首批次）
- `cargo test --lib` 全部通过
- 前端：35 个测试（不变），TypeScript 0 错误，ESLint 0 错误

---

## [0.3.6] - 2026-07-23

### 新增

- **桌面图标重新设计：「悬壶本草」药葫芦** — 用图形替代旧版「印章+本字」，解决 16/32px 小尺寸下文字模糊问题。深绿渐变圆角背景 + 中央白色药葫芦（中医药「悬壶济世」经典符号）+ 束腰处翠绿本草叶 + 顶部朱砂红葫芦口 + 底部金色弧线。4x 超采样 + LANCZOS 缩小抗锯齿，ICO 嵌入 7 个分辨率（16/24/32/48/64/128/256，38.2KB）
- **`generate_icon.py` 重写** — 简化葫芦几何（两个白色椭圆 + 束腰梯形同色重叠自然融合），删除根目录旧版研钵脚本

### 优化

- **图标对比度提升** — 深绿背景(#1E4530→#122A1E) + 白色葫芦主体(#FDFAF5) + 左侧高光模糊层，各尺寸下轮廓清晰可辨

---

## [0.3.5] - 2026-07-23

### 新增

- **批次 + 效期管理**：库存表从「一药一行」改为「一批次一行」，支持同药材多批次、生产日期与效期录入。新增 `008_batch_expiry.sql` 迁移，重建 inventory 表（移除 medicine_id UNIQUE 约束，新增 batch_no/production_date/expiry_date 字段 + 联合唯一索引），存量数据自动转为 batch_no='初始库存'、效期为 NULL
- **FEFO 近效期优先出库**：出库时自动按「近效期 → 无效期 → 入库时间」顺序跨批次扣减，新增 `select_batches_fefo` 辅助函数遍历累加直至满足需求量，库存不足时返回错误
- **效期预警查询**：新增 `list_expiring_batches` 后端命令，查询指定天数内到期且库存 > 0 的批次，按效期升序返回
- **库存页面效期预警横幅**：Inventory 页顶部展示近 30 天到期/已过期批次，红色标签标已过期、橙色标签标近效期，前 5 项预览
- **批次筛选模式**：库存表新增「近效期」筛选标签，与原有「全部/低库存/零库存」并列
- **入库批次录入**：入库 Modal 新增批次号、生产日期、效期三个输入项（出库时隐藏，显示 FEFO 提示）；批次号留空自动按时间戳生成，同批次号入库自动合并数量

### 优化

- **处方扣库存改为 FEFO 跨批次**：`create_prescription` 从单行 UPDATE 改为调用 `select_batches_fefo` 逐批次扣减，`prescription_items` 记录 `batch_id` 用于精确回扣
- **删除处方精确回扣**：`delete_prescription` 优先回扣到原 `batch_id`，批次不存在则回扣到该药材的「初始库存」或第一个批次
- **看板低库存统计聚合**：`get_dashboard_data` 的低库存判断从单行 `quantity <= min_stock` 改为按药材 `SUM(quantity) <= MIN(min_stock)` 聚合，避免一药多批时误报
- **批量导入新批次语义**：`batch_import_medicines` 已有药材不再覆盖库存，改为新建批次行（batch_no='导入批次-{时间戳}'），保留历史批次
- **库存列表按批次行返回**：`list_inventory` ORDER BY 改为 `medicine_id ASC, batch_no ASC`，前端表格新增批次号、效期列
- **库存统计按药材去重**：前端 Inventory 页「在库品种」「低库存」「零库存」统计改为按 medicine_id 聚合，不因多批次重复计数
- **出库预校验改为总库存**：前端出库前检查该药材跨批次总库存，而非单批次余量

### 测试

- 后端：52 → 60 个测试（+8 个批次专项测试：FEFO 顺序、无效期排后、库存不足报错、同批合并、新批新建、跨批扣减、效期预警查询、低库存聚合）
- 修复 `get_quantity` 测试辅助函数为 `SUM(quantity)` 聚合，适配一药多批
- `cargo test --lib` 全部通过
- 前端：35 个测试（不变），TypeScript 0 错误，ESLint 0 错误

---

## [0.3.4] - 2026-07-23

### 新增

- **药材库扩充至 400 味**：新增 `007_expand_herbs.sql` 迁移，在原 319 味（300 种子 + 19 补充）基础上补充 81 味常用中药材，覆盖清热药(15)、泻下药(1)、祛风湿药(5)、利水渗湿药(3)、温里药(2)、理气药(3)、消食药(2)、驱虫药(4)、止血药(3)、活血化瘀药(5)、化痰止咳平喘药(3)、安神药(3)、平肝息风药(3)、开窍药(2)、补虚药(5)、收涩药(5)、攻毒杀虫止痒药(6)、拔毒化腐生肌药(4)、其他常用(7) 共 19 个分类，数据来源《中药学》教材 + 《中国药典》
- **扩充药材库存初始化**：每味新增药材自动初始化库存 quantity=1000g、min_stock=100g、价格区间 0.05~80.00 元/g（与 `006_fix_price_unit.sql` 修复后元/g 基准一致）

### 测试

- 后端：52 个测试（不变，更新 `test_seed_data_inserted` 断言 319 → 400）
- `cargo test --lib` 全部通过

---

## [0.3.3] - 2026-07-23

### 新增

- **桌面图标重新设计**：「东方本草」篆刻印章风格 — 圆角方形深绿渐变背景 + 中央朱砂红印章（白色「本」字）+ 印章两侧装饰性叶片 + 底部金色弧线。生成脚本 `generate_icon.py` 直接用 Pillow 绘制位图，输出多分辨率 PNG（32/128/128@2x）、ICO（7 个分辨率嵌入，24.47KB）、SVG 矢量源
- **`formatError` 统一错误提示工具**：将 Rust 后端原始错误字符串映射为中文友好提示（库存不足、唯一约束、外键约束、网络异常等 6 种已知模式 + 未知错误兜底）
- **`Inventory` 出库预校验**：前端先检查库存余量，避免等后端拒绝；提示语带上当前库存与单位
- **`Inventory` Modal 标题响应式**：用 `Form.useWatch('is_in')` 替代 `getFieldValue`，操作类型切换时 Modal 标题实时更新

### 优化

- **React Query `placeholderData`**：全局配置 `(prev) => prev`，搜索关键字切换时保留上一次数据，消除表格闪烁加载态
- **`Settings` 还原后强制刷新**：`window.location.reload()` 替代 `invalidateQueries`，避免组件持有旧引用导致新旧数据混合状态
- **Vite `manualChunks` 新增 dayjs 分包**：`date-vendor` 独立分包，长期稳定无需随业务 chunk 变化失效缓存
- **antd 5.25+ API 对齐**：`destroyOnClose` → `destroyOnHidden`（MedicineList、Patients）
- **App.tsx theme 提升模块顶层**：补充文档注释，说明主题色对应业务语义
- **死代码清理**：删除前端从未调用的 `getMedicine` / `getPatient` 函数与 `DataVersion` interface

---

## [0.3.2] - 2026-07-23

### 新增

- **快速更新（无感更新）**：应用启动后延迟 1.5s 后台静默检查 Gitee Release，发现新版本则流式下载到 `%APPDATA%/com.medicine.system/downloads/`，下载完成后弹窗提示"立即更新"。用户确认后调用 NSIS 静默安装（`/S` 参数）+ 应用自动退出（`app_handle.exit(0)`），安装程序接管覆盖安装
- **`check_and_download_silently` 后端命令**：合并"检查 + 下载"为单一命令，内部完成版本比较，仅当 `remote > current` 时下载；下载失败仍返回 `has_update=true` 让前端可降级到 Settings 页手动重试
- **`install_update` 静默安装参数**：新增 `silent: Option<bool>` 参数，`true` 时传 `/S` 给 NSIS 安装程序并启动 500ms 定时器后调用 `app.exit(0)`
- **版本比较工具函数 + 6 个单元测试**：`is_newer_version` / `version_segments` 处理 `v` 前缀与非数字段
- **`SilentUpdateResult` 类型**：Rust + TypeScript 双端对齐

### 优化

- **updater.rs 重构**：抽取 `build_download_path` / `download_to_path` 公共函数，消除 `download_update` 与 `check_and_download_silently` 之间的代码重复；`download_to_path` 接受 `Option<&Channel>` 支持有进度/无进度两种模式
- **MainLayout 启动检查**：通过 `useEffect` + `setTimeout(1500)` 延迟触发，避免与首屏数据请求争抢网络；失败静默不打扰用户
- **Settings 页保留手动更新路径**：手动点击"启动安装程序"显式传 `silent=false`，仍走 NSIS 安装向导 UI

### 修复

- **网络异常不影响启动**：`check_and_download_silently` 在 Gitee API 请求失败时直接 reject，前端 `.catch()` 静默吞掉，不弹任何错误提示

### 测试

- 后端：46 → 52 个测试（+6 个版本比较单元测试）
- 前端：35 个测试（不变）
- TypeScript 严格模式 0 错误
- ESLint 0 错误

---

## [0.3.1] - 2026-07-22

### 修复

- **价格单位错误**：`005_redesign_prices.sql` 将 `inventory.price` 设为"元/100g"语义，但系统计算公式 `quantity × price` 按"元/g"计算，导致所有金额放大 100 倍。新增 `006_fix_price_unit.sql` 迁移，将 `inventory` / `prescription_items` / `inventory_history` / `prescriptions` 四张表的 `price` / `amount` / `total_amount` 字段统一除以 100 转为"元/g"，python_app 种子数据同步修正

## [0.3.0] - 2026-07-22

### 新增

- **库存变更历史查询**：后端 `list_inventory_history` 命令支持按药材、类型、日期范围筛选；前端 Inventory 页新增「历史」按钮 + Drawer（720px）展示变更明细，类型颜色标识（入库=绿、出库=橙、退库=蓝）
- **操作日志查询**：后端 `list_operation_logs` 命令支持按操作类型、目标类型、日期范围筛选；前端 Settings 页新增「操作日志」卡片（最近 100 条），按类型筛选（CREATE / UPDATE / DELETE / STOCK / IMPORT）
- **处方后端日期筛选**：`list_prescriptions` 签名增加 `start_date` / `end_date` 参数，前端 History 页改用后端 SQL `date(created_at) BETWEEN` 过滤，消除前端全量加载后过滤的性能问题
- **6 个后端单元测试**：库存历史筛选（2）、操作日志筛选（2）、batch_import HashMap 预查模式（2）

### 修复

- **处方 created_at 丢失**：`create_prescription` 的 INSERT 增加条件性 created_at 字段，用户选择的开方日期不再被后端静默丢弃
- **时区不一致**：`update_patient` 的 `datetime('now','localtime')` 改为 `CURRENT_TIMESTAMP`，与其它表时间戳一致
- **路径遍历漏洞**：`save_text_to_downloads` 的 filename 校验禁止 `/`、`\`、`..`、`\0`，防止写入任意路径
- **删除药材破坏处方审计**：`delete_medicine` 先 `COUNT(*) FROM prescription_items WHERE medicine_id=?`，被引用时拒绝删除并提示
- **前端金额篡改**：`create_prescription` 的 `total_amount` 由服务端 `items.iter().map(|i| i.amount).sum()` 重新计算，不信任前端传入

### 优化

- **SQLite 性能**：启用 WAL 模式 + `synchronous=NORMAL` + `busy_timeout=5000` + `cache_size=-8000` + `foreign_keys=ON` 五项 PRAGMA
- **batch_import N+1 消除**：循环前 `SELECT id, name FROM medicines WHERE name IN (...)` 一次性预查所有已存在药材到 HashMap，循环内 O(1) 查找替代 per-record SQL 查询；新建药材后更新 HashMap，同批次重复名称走 UPDATE
- **CRUD 事务原子化**：`create_medicine` / `update_medicine` / `delete_medicine` / `create_patient` / `update_patient` / `delete_patient` 的数据操作 + `log_operation` 包裹在 `unchecked_transaction()` 中，防止中途失败导致数据与审计日志不一致

### 测试

- 后端：40 → 46 个测试（+6）
- 前端：35 个测试（不变）
- TypeScript 严格模式 0 错误
- ESLint 0 错误

---

## [0.2.0] - 2026-07-21

### 新增

- **319 味中药材内置库**：含别名、分类、药性、归经、功效、主治、用法、用量、禁忌、备注
- **32 张经典方剂模板**：四君子汤、六味地黄丸、桂枝汤、逍遥散等，一键导入自动匹配药材
- **真实市场参考价**：基于实际市场调研的价格数据
- **自定义应用图标**：中药材主题 SVG 图标，多分辨率（32/128/256px）
- **患者档案管理**：患者 CRUD + 历史处方关联 + 消费统计
- **批量导入**：CSV 解析 + 预览 + UPSERT + 实时进度
- **数据备份与还原**：MD5 校验 + 备份列表 + 一键还原
- **Gitee 自动更新**：检查更新 + 流式下载 + 进度条 + 启动安装

### 优化

- **前端分包**：antd-vendor / react-vendor / query-vendor / icons-vendor 四 chunk 分离，@ant-design/icons 独立为 16KB chunk
- **路由懒加载**：9 个页面均使用 `React.lazy` + `Suspense`

---

## [0.1.0] - 2026-07-20

### 首次发布

- 基础架构：Tauri 2.x + React 18 + TypeScript + Rust + SQLite
- 药材管理 CRUD
- 开处方 + 十八反十九畏配伍禁忌预警
- 库存管理 + 入库 / 出库
- 处方历史 + 打印
- 销售统计（5 种时间范围 + TOP10 + 趋势）
- 首页看板
