<p align="center">
  <img src="docs/images/mark.svg" width="80" height="80" alt="">
</p>
<h1 align="center">Codex 降智测试</h1>
<p align="center">
  在 <a href="https://github.com/zyycn/codex-proxy-rs">Codex Proxy RS</a> 里对比多个账号的答题表现、绘图效果和音频支持情况。
</p>
<p align="center">
  <a href="#从源码安装">从源码安装</a> ·
  <a href="#第一次测试">第一次测试</a> ·
  <a href="#如何判读">如何判读</a> ·
  <a href="#自动巡检">自动巡检</a> ·
  <a href="#可选网关">可选网关</a>
</p>

> [!IMPORTANT]
> 本分支基于 [Bodada798/cpr-degradation-test v1.1.4](https://github.com/Bodada798/cpr-degradation-test/tree/a8a613d5aa7039b9071430ad489c7a5fef50ecf2)。**v1.1.9 按账号独立计时，每个北京时间自然小时最多开始一轮，轮间随机等待 30～60 分钟。** 升级后自动替换旧的等待间隔，保留原有巡检开关和每轮测试次数。「降级时登出全部设备」默认关闭。「降级时停用账号」默认开启，即使是最后一个可用账号也会停用。若希望只记录结果，可在「设置 → 自动巡检」中关闭「降级时停用账号」并保存。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/candy-dark.png">
  <img src="docs/images/candy-light.png" width="100%" alt="糖果测试界面：同一模型和推理强度下，三个示例账号的正确率分别为 92%、55% 和 100%，可查看逐次记录。">
</picture>

<p align="center"><sub>插件界面预览 · 账号、时间和结果均为模拟数据，不代表模型评测结论。</sub></p>

## 如何判读

| 模式 | 测试内容 | 结果怎么看 |
| :--- | :--- | :--- |
| 🍬 **糖果** | 用固定题目比较不同账号的回答 | 回答中出现独立数字 `21` 即算答对；`21个` 算，`121` 不算。不检查推理过程。 |
| 🪶 **鹈鹕** | 让模型生成骑自行车的鹈鹕，保存 HTML 或 SVG | 在沙箱里对比画面细节和动作。生成成功不等于画得好，插件不自动打分。 |
| 🎧 **音频快检** | 向固定模型发送 0.5 秒合成 WAV 音频 | 区分接受、明确拒收和无法判断。只有匹配特定 HTTP 400 错误时才判为不支持音频。 |

**为什么截图里的 `demo-beta` 有 12 条记录，正确率却是 6/11？** 其中一次请求出错。糖果页按账号保留最近 20 条记录，只统计当前模型和推理强度下已完成、未出错且未跳过的回答。图中 6 次答对、5 次答错，所以显示 55%。

> [!NOTE]
> 单次答错或拒收音频不能证明模型被替换。比较账号时，先固定模型和推理强度，再展开历史检查回答、耗时和 Token 用量。

## 从源码安装

| 项目 | 要求 |
| :--- | :--- |
| 插件 | `community.degradation-test` · **v1.1.9**，不自动继承其他发布者的实例或历史 |
| 宿主 | Codex Proxy RS `>=3.69.0, <4.0.0`，见 [plugin.json](plugin.json) |
| 构建环境 | 以下以 Linux 本机构建为例：Rust 1.99.1+、Node.js 24、pnpm 11、[cpr-plugin CLI](https://github.com/zyycn/codex-proxy-rs/tree/v3.66.0/backend/apps/plugin-cli) |

**1. 获取源码并构建前端。** 管理页依赖宿主提供的 `window.codexProxyPlugin`，不能作为独立网站使用。

```sh
git clone https://github.com/jinshenganyuci/cpr-degradation-test.git
cd cpr-degradation-test
pnpm --dir frontend install --frozen-lockfile
pnpm --dir frontend run build
```

**2. 测试并构建后端。** [Cargo.toml](backend/Cargo.toml) 已锁定[上游 SDK 版本](https://github.com/zyycn/codex-proxy-rs/tree/6481662f93f88dc9afe699d9507b7df8c063b11c/backend/crates/gateway-plugin/sdk)，不需要另外复制 SDK 目录。

```sh
cargo test --manifest-path backend/Cargo.toml --locked
cargo build --manifest-path backend/Cargo.toml --release --locked
```

**3. 打包并安装。** 以下命令在仓库根目录运行，示例为本机构建。交叉编译时请指定与宿主匹配的目标平台和对应的二进制文件。将 `dist/` 中生成的安装包导入宿主的插件管理页，然后启用插件。

```sh
cpr-plugin package \
  --manifest plugin.json \
  --binary backend/target/release/degradation-test \
  --target "$(rustc -vV | sed -n 's/^host: //p')" \
  --resource-map web=frontend/dist \
  --output-dir dist
```

## 第一次测试

1. 在宿主的账号管理页确认至少有一个已启用的 OpenAI 账号，并检查该账号绑定的代理。
2. 打开 **降智测试 → 糖果**，选择客户端 Key、测试模型和推理强度，将「每账户次数」设为 **1**。
3. 点击某个账号右侧的 **测试**。完成后点击账号名称，查看原始回答和逐次记录。

> [!TIP]
> **先选账号，再批量测试。** 未勾选账号时，工具栏显示「测试全部」，会遍历当前筛选范围内可测试的账号。勾选后按钮变为「测试所选」。每次实际调用都会消耗所选 Key 的用量。

## 自动巡检

**升级** 请在 CPR 的「插件管理」找到现有「降智测试」，通过「管理 → 手动安装版本」选择[本仓库](https://github.com/jinshenganyuci/cpr-degradation-test)的 v1.1.9 或上传对应平台的安装包，校验后确认切换。保留原实例和插件 ID，以便沿用设置与记录。无需配置管理员密钥。

**首次配置** 在「设置 → 自动巡检」选一种检测方式、账号分组和客户端 Key，开启总开关并保存。三个页面共用这一套设置，每轮只执行选中的方式。切换页面不会改变巡检方式。

**巡检时间** 每个账号单独计时，糖果题、音频快检和鹈鹕共用这个账号的计时记录。切换检测方式或重启插件不会提前开一轮。不同账号可在同一小时内巡检。

下一轮从本轮检测结束后 30 分钟和下一个北京时间整点中取较晚的时间作为起点，最晚安排在本轮结束后 60 分钟。在这个区间里随机选一次，刷新页面不会重新抽取。正好整点结束时，唯一可选时间就是下一整点。暂停时段、服务离线或排队可能推迟实际执行，不会补跑错过的轮次。

| 本轮结束时间（北京时间） | 下轮随机计划时间（北京时间） |
| --- | --- |
| 10:10 | 11:00～11:10 |
| 10:40 | 11:10～11:40 |
| 23:55 | 次日 00:25～00:55 |

糖果题同一轮答错后立即重试，默认每轮最多 3 次，答对即结束本轮。手动测试和批量测试不受上述时间限制，也不会重置自动巡检计时。升级时优先按最近一次自动巡检记录计算，历史已清空时使用旧计划时间保守估算。

- 选择「全部 OpenAI 分组」可覆盖所有已启用且开启「参与巡检」的 OpenAI 账号。客户端 Key 用于发起请求和结算，须有对应账号和模型的权限。
- 账号先排 Pro（含 ProLite、ProMax），再排 Plus，最后排其他套餐。各组内已启用账号排在停用账号前面，同状态保留原顺序。「参与巡检」不影响排序。
- 「参与巡检」决定单个账号是否接受检查，糖果页与音频页同步。三个页面的「启用」开关可以直接改变 CPR 账号调度状态，影响使用该账号的所有 Key。操作只针对当前账号，保留「参与巡检」设置和历史。正在测试的账号需等本轮结束再切换。
- 「降级时停用账号」适用于糖果和音频快检。关闭后只记录结果。每次请求只针对当前账号，停用后所有使用该账号的 Key 都会受影响。

| 检测方式 | 自动停用条件 |
| :--- | :--- |
| 糖果题 | 同一轮连续答错达到「每账号每轮最多测试次数」。任意一次答对就结束本轮，请求出错或没有完整回答时不停用。 |
| 音频快检 | 仅在上游明确返回不支持音频输入的特定 HTTP 400 错误时停用。 |
| 鹈鹕 | 每轮生成一次并归档，供人工检查，不会停用。 |

手动测试、批量测试、导入记录和历史降级标记均不会触发停用。插件保存本轮结果后，复核设置、凭据版本和账号范围，再通过 CPR 的插件身份调用与账号管理页相同的停用接口。账号、凭据和历史均保留。展开糖果页或音频页的账号可查看最近一次处理时间与结果。若提示「停用结果未确认」，请在 CPR「账号管理」核对当前状态。停用后不再巡检。若凭据仍有效，打开该账号的「启用」开关即可恢复调度。

### 降级时登出全部设备

仅适用于 OpenAI OAuth 账号。在「设置 → 自动巡检」中选择糖果题或音频快检，开启自动巡检和「降级时停用账号」，再打开「降级时登出全部设备」。点击「保存巡检设置」后选择「确认开启并保存」。关闭自动停用并保存会同时关闭自动登出。

- 只处理本轮自动巡检确认降级、且 CPR 已成功停用的那个账号。手动测试、批量测试、手动停用和升级前的记录都不会触发登出。
- 插件通过 CPR 的[登录设备接口](https://github.com/zyycn/codex-proxy-rs/blob/v3.69.0/docs/api.md#登录设备)查询该账号的设备版本，复核账号、停用状态、巡检范围和设置，再提交一次「登出全部设备」。插件不保存设备列表。若查询失败、复核未通过或提交结果不明确，插件不会自动重发，也不会自动启用账号。
- 在糖果或音频快检列表展开账号可查看处理结果。「已提交全部设备登出请求」表示上游已受理，生效可能需要最多 30 分钟。当前设备也可能退出，CPR 凭据失效后需重新授权。若结果未确认，可在 CPR「账号管理 → 登录设备」核对。[OpenAI 的设备列表](https://help.openai.com/en/articles/20001257-managing-active-sessions-in-chatgpt)不包含 Codex CLI 会话。

## 可选网关

不部署网关也能运行三种测试。[gateway.py](gateway.py) 是独立的本机服务，用于按北京时间控制 API 开放时段，并与巡检同步。未连接网关时，设置页会显示备用巡检时段，不影响手动测试。若已部署却无法连接，请检查控制套接字路径、容器挂载和读写权限。网关保存失败时，以重新读取的结果为准。

<details>
<summary><strong>展开查看接入条件、环境变量和本地测试</strong></summary>

通过 systemd 套接字激活，把一个私有 Unix 流套接字作为文件描述符 3 传入网关，并用 `StateDirectory=` 提供状态目录。只允许授权进程访问控制套接字。

| 变量 | 设置位置 | 说明 |
| :--- | :--- | :--- |
| `CPR_RELAY_SOCKET` | 插件进程 | 默认 `/run/cpr-relay/control.sock`。宿主在容器内时，确保容器能访问该路径。 |
| `CPR_LISTEN_PORT` | 网关服务 | 网关监听的本机端口，必填。 |
| `CPR_UPSTREAM_PORT` | 网关服务 | 上游服务的本机端口，必填，不能与监听端口相同。 |

网关只监听和连接 `127.0.0.1`，不能代替认证或 TLS。接入前核对暂停时间与每日浮动范围，进入暂停时段会影响正在进行的流式请求。

在带时区数据的 Linux 环境下，使用 Python 3.12 运行以下检查。测试只使用临时文件、Unix 套接字与本机回环连接。

```sh
python3 test_gateway.py
```

</details>

## 隐私与许可

账号、客户端 Key 和模型调用由宿主管理。管理页和历史记录可能包含账号名称、邮箱、回答及生成的页面。请限制访问权限；分享截图或提交问题前，先核对并遮盖敏感内容。

本项目采用 [GPL-3.0-only](LICENSE)。糖果题、判定逻辑及部分界面样式参考 [Nanboom233/codex-candy-eval](https://github.com/Nanboom233/codex-candy-eval) 和 Sub2API 实现。保留原许可文本：[糖果测试](LICENSE.candy-upstream) · [上游](LICENSE.upstream) · [界面](LICENSE.ui)。[宿主 SDK](https://github.com/zyycn/codex-proxy-rs) 和 [UI 组件库](https://github.com/zyycn/codex-proxy-ui) 遵循各自许可。
