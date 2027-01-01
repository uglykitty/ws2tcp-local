# ws2tcp-local

[systemd 服务模板](examples/systemd/README.md)

[English](README.md)

`ws2tcp-local` 是一个本地 HTTP 代理客户端，用于配合
`ws2tcp-router` 使用。

它接收浏览器或其他客户端的本地代理请求。自动代理模式下，它使用内置 gfwlist
域名规则为每个目标 TCP 地址选择路由：命中规则的域名会通过远端 WebSocket
router，未命中的域名会本地直连。全局代理模式下，所有请求都会通过远端
WebSocket router，且不会下载 gfwlist。它同时支持 HTTP `CONNECT` 隧道请求和
普通 `http://` 代理请求，也可以选择性地额外监听一个 SOCKS5（`socks5h`）
端口：主机名会原样转发给网关或直连目标，不会在本地解析。

```text
命中规则: browser -> ws2tcp-local -> ws://gateway/tcp:<host>:<port> -> ws2tcp-router -> <host>:<port>
未命中:   browser -> ws2tcp-local -> <host>:<port>
```

在 `auto` 代理模式下，`ws2tcp-local` 启动时会从下面的 URL 检查并解析
gfwlist，之后按可配置间隔刷新，默认 60 秒。优先使用主 URL，主 URL 不可达时
回退到 GitLab：

```text
https://wangguofang.net/raw.githubusercontent.com/gfwlist/gfwlist/master/gfwlist.txt
https://gitlab.com/gfwlist/gfwlist/raw/master/gfwlist.txt
```

要使用其他来源，可以在配置文件里设置 `gfwlist_urls`，或者重复使用 `--gfwlist-url`。
这些 URL 按顺序尝试，并且会替换内置的 URL：之后不会再尝试内置 URL。下载后的 `gfwlist.txt` 会缓存到当前平台的缓存目录：

- Linux 和其他类 Unix 系统：`$XDG_CACHE_HOME/ws2tcp-local/gfwlist.txt`；未设置
  `XDG_CACHE_HOME` 时使用 `~/.cache/ws2tcp-local/gfwlist.txt`。
- macOS：`~/Library/Caches/ws2tcp-local/gfwlist.txt`。
- Windows：`%LOCALAPPDATA%\ws2tcp-local\gfwlist.txt`。

首次下载成功后，`ws2tcp-local` 会把远端 `Last-Modified` 时间记录到本地缓存文件上。
后续启动和定时刷新时会比较本地缓存文件时间和远端 `Last-Modified` 时间，只有不一致时
才重新下载。如果在可用规则加载前失败，`auto` 模式默认直连；只有命中已加载规则集的
主机才会通过 WebSocket gateway。也可以通过 TOML 配置文件合并自定义域名规则文件；
在 `auto` 模式下，该文件会按同样的刷新间隔检查，并且只有文件修改时间变化时才重新
加载。将代理模式设为 `global` 时会跳过规则加载，并代理所有请求。

## 构建

`ws2tcp-local-core` 以 git 子模块的形式包含在仓库中。克隆时需要带上子模块，
或者在已有的检出中初始化子模块：

```bash
git clone --recursive https://github.com/uglykitty/ws2tcp-local.git
# 或者在已有的检出中：
git submodule update --init

cargo build --release
```

## 运行

```bash
cargo run -- --listen 127.0.0.1:3128 --gateway ws://1.2.3.4:8000
```

然后将浏览器或系统代理设置为 HTTP 代理 `127.0.0.1:3128`。

如果还想暴露一个 SOCKS5（`socks5h`）代理，传入 `--socks-listen`。不带值时
默认监听 `127.0.0.1:1080`；带值则使用指定地址。完全不传该参数则不启动
SOCKS5 监听：

```bash
cargo run -- --listen 127.0.0.1:3128 --socks-listen --gateway wss://example.com
```

SOCKS5 监听与 HTTP 监听共用同一个 gateway、路由规则和代理模式，且只支持
无认证（no-authentication）的 SOCKS5 方式。同时支持 `CONNECT` 和
`UDP ASSOCIATE`：UDP 客户端会拿到一个本地中继端口，同一个 association 内可以
向任意多个目标发送数据报，每个目标各自按照和 `CONNECT` 相同的路由规则，
经网关（需要 `ws2tcp-router` 0.2.0 及以上版本）转发或直接连接。某个目标
60 秒没有任何流量，或者 SOCKS5 控制连接本身关闭时，会被关闭。

如果远端 router 需要 HTTP Basic 认证：

```bash
cargo run -- --listen 127.0.0.1:3128 --gateway wss://example.com --basic-auth user:pass
```

也可以使用环境变量：

```bash
WS2TCP_LOCAL_BASIC_AUTH=user:pass cargo run -- --gateway wss://example.com
```

`ws2tcp-local` 同一时间只使用一种方式向 gateway 认证，用 `--auth-mode`（或配置文件中的 `auth_mode`）选择。默认是 `token`。
在每个连接上发送 Basic 认证只是为了兼容没有 token 认证的 router 而保留，之后会被逐步去掉。

- `token`（默认）：需要支持 token 认证的 `ws2tcp-router`（配置了认证信息时默认启用）。不发送健康检查：客户端用 `--basic-auth` 提供的认证信息登录一次
  （`POST /auth/token`），这次登录就是检查。之后用会在后台自动续期的短期 access token 建立隧道，不再在每个连接上发送密码。
  不会回退到 Basic 认证：登录失败（认证信息错误、gateway 无法连接或没有 token 端点）时，启动会带着原因失败。
  与 `basic` 相比，代价是不再确认 gateway 是 `ws2tcp-router`、以及 WebSocket 升级能否通过，这些会在第一个隧道时才暴露。
- `basic`（仅为兼容）：启动时用 Basic 认证对 gateway 做一次健康检查。如果认证信息错误，会提示需要修正的地方并以状态码 1 退出，
  不会启动代理；gateway 无法连接，或者是不支持 `/` 健康检查的旧版 `ws2tcp-router` 时也会退出。之后每个代理连接都发送
  Basic 认证信息，启动时还会输出一条提示，说明该模式即将被淘汰。

没有认证信息（没有 `--basic-auth`，也没有 `WS2TCP_LOCAL_BASIC_AUTH`）表示未开启认证：两种模式下启动时都不会发送任何请求，
代理直接启动，无认证地使用 gateway。

```bash
cargo run -- --gateway wss://example.com --basic-auth user:pass
```

没有 token 认证的 router（旧版 `ws2tcp-router`）需要使用兼容模式：

```bash
cargo run -- --gateway wss://example.com --basic-auth user:pass --auth-mode basic
```

如果前面有反向代理，`token` 模式还要求同一个路径前缀把纯 HTTP 的 `POST <gateway>/auth/token` 和
`POST <gateway>/auth/refresh` 转发给 router。

`wss://` gateway 也受支持：

```bash
cargo run -- --listen 127.0.0.1:3128 --gateway wss://example.com
```

直连 `ws2tcp-router` 时，gateway URL 不应包含路径前缀：
`ws2tcp-local` 会在后面追加 `/tcp:<host>:<port>`，而
`ws2tcp-router` 要求最终的 WebSocket 请求路径以 `/tcp:` 开头。

只有当前面有反向代理，并且反向代理会在转发 WebSocket upgrade 请求前剥离
路径前缀时，才使用 `wss://example.com/router` 这类 gateway。此时
`ws2tcp-local` 会连接 `/router/tcp:<host>:<port>`，反向代理必须把它转发为
`/tcp:<host>:<port>` 给 `ws2tcp-router`。

## Linux 和 Windows 进程内 TUN 与独立 DNS 转发

在 Linux 和 Windows 上，`--tun` 始终接管 IPv4 和 IPv6，`--proxy-mode` 决定流量的出口。
Linux 下请使用专用服务账号。接管会影响当前网络命名空间内其他用户的流量，包括局域网流量。

| 参数 | 入口 | 转发策略 |
| --- | --- | --- |
| `--proxy-mode auto` | HTTP，可选 SOCKS5 | 按规则分流 |
| `--proxy-mode global` | HTTP，可选 SOCKS5 | 全部走 Router |
| `--tun --proxy-mode auto` | 双栈 TUN，可同时提供代理端口 | 按规则分流 |
| `--tun --proxy-mode global` | 双栈 TUN，可同时提供代理端口 | 全部走 Router |

未在命令行或配置文件指定策略时，启用 TUN 默认使用 `global`，否则使用 `auto`。
`--no-http` 关闭 HTTP 入口，`--socks-listen` 开启 SOCKS5。TUN 相关选项仅支持命令行。
将示例网关替换为实际地址后，按需选择以下命令之一。

```sh
# 双栈接管，全部通过 Router 转发
ws2tcp-local --gateway wss://example.com/tunnel --tun --no-http --proxy-mode global

# 双栈接管，通过 Fake-IP 恢复域名，按规则选择 Router 或直连
ws2tcp-local --gateway wss://example.com/tunnel --tun --no-http \
  --proxy-mode auto
```

### Windows 设置

1. 使用 Windows 的 `-tun.zip` 发布包时，完整解压并保留同目录中的 DLL。
   如果单独下载了 EXE，请从 [Wintun 官网](https://www.wintun.net/) 下载驱动包（已测试 0.14.1）。
   将 `wintun/bin/amd64/wintun.dll` 放在与程序相同的可信目录。ARM64 版本使用
   `arm64` 目录里的 DLL。普通 HTTP/SOCKS 模式不加载此 DLL。
2. 以管理员身份打开 PowerShell，使用已有网关配置启动。

   ```powershell
   .\ws2tcp-local.exe --config .\ws2tcp-local.toml --tun --no-http --proxy-mode global
   ```

3. 按 Ctrl+C 或 Ctrl+Break 退出，程序会删除临时网卡和路由。可在隔离的虚拟机中运行
   `python tests/windows_tun.py target/release/ws2tcp-local.exe` 验证收发和清理。

Windows 在 `auto` 模式下只将 Fake-IP 地址池路由到 Wintun。
`global` 模式为每个地址族添加两条 /1 路由，并为网关和上游 DNS 设置例外。
Wintun 使用 `198.18.0.2` 作为 DNS，物理网卡的 DNS 配置保持不变。
切换网络后请重启。远程测试前请确认管理连接有独立路由。

### Linux 设置与通用行为

- Linux 需要 `/dev/net/tun` 读写权限、`CAP_NET_ADMIN` 和 IPv6 支持。任一地址族配置失败时回滚并退出。
  CLI 通过 rtnetlink 直接配置路由。使用专用服务账号时，请限制只有该账号可执行程序，
  并在每次安装后运行 `sudo setcap cap_net_admin=ep /usr/local/bin/ws2tcp-local`。
  接口地址可用 `--tun-address` 和 `--tun-address6` 设置，默认分别为 `198.18.0.1/32` 和 `fd53:7773:3274::1/128`。
- TUN 收到域名的 A、AAAA 查询时统一分配 Fake-IP，与代理规则、学习开关无关。
  localhost、网关、上游代理域名保留原 DNS 路径，防止回环。
  新 TCP 和 UDP 流建立时按当前模式和规则分流。直连由 TUN 启动前保存的 DNS 服务器解析，代理由 Router 解析。
  拿到 Fake-IP 不代表域名真实存在。
- 通过 `--fake-ip-family` 或 TOML `fake_ip_family` 控制所有合成地址，默认 `dual`。
  `ipv4` 对 AAAA 查询返回 NOERROR 空应答，`ipv6` 对 A 查询返回相同空应答。
  旧名称 `--dns-family` 和 `dns_family` 仍可用。
- Linux 的 `auto` 模式只接管两个 Fake-IP 网段。请将客户端 DNS 指向 `198.18.0.2`，
  以便按域名分流。局域网和 WireGuard 保持原有路由。
- Linux 为 IPv4 和 IPv6 分别使用策略路由表 20265 和优先级 8999、9000 的规则。
  本机地址、优先级更高的规则和 Local 所属 UID 的普通出站连接保留原有路径。
  同一 UID 下的其他应用也会绕过接管。不要在同一账号下运行需要代理的客户端。
  正常退出清理规则。强制终止后临时路由自动消失，相同 UID 和接口地址重启时可复用遗留规则。
- 开启 TUN 后自动启用 Fake-IP 并接管进入 TUN 的 UDP/TCP 53 端口查询。
  启动时自动选择系统配置中的首个有效 DNS 服务器，未检测到时明确报错。
  Linux 下不修改系统 DNS。回环查询、DoH、DoT 不会被改写。
- Fake-IP 的 A 和 AAAA 查询分别从 `198.18.0.0/15` 和 `fd53:7773:3274::/111` 分配地址。TTL 为 60 秒，
  映射保留 10 分钟，活跃连接继续持有映射。已知虚拟地址可反查 PTR。
  使用 Fake-IP 的域名查询 HTTPS 和 SVCB 时返回空答案。其他记录类型转给上游。
  映射只存在内存中。重启后请清理客户端 DNS 缓存，未知虚拟地址会被拒绝。
- TUN 只转发 TCP 和 UDP，其他进入 TUN 的协议可能被丢弃。

### 独立 DNS 转发

独立 DNS 服务仅转发显式发往回环监听地址的 UDP 和 TCP 查询。请指定上游 IP 和端口：

```sh
ws2tcp-local dns --upstream 127.0.0.1:5300
dig @127.0.0.1 -p 1053 example.org
```

默认监听 `127.0.0.1:1053`，可用 `--listen` 修改。不改系统 DNS，不劫持 53 端口，不生成 Fake-IP。
上游超时为 5 秒，失败时丢弃 UDP 查询或关闭 TCP 连接。

## 配置文件

支持 TOML 配置文件：

```toml
listen = "127.0.0.1:3128"
# socks_listen = "127.0.0.1:1080"
gateway = "wss://example.com"
buffer_size = 16384
log_level = "ws2tcp_local=info"
proxy_mode = "auto"
insecure = false
custom_domain_rules = "custom-domains.txt"
rule_refresh_interval_secs = 60
# 建连超时秒数，包含上游代理或网关握手。可用 --connect-timeout-secs 覆盖，不限制连接建立后的转发时长。
connect_timeout_secs = 10
# gfwlist_urls = ["https://mirror.example/gfwlist.txt"]
```

启动时指定配置文件：

```bash
cargo run -- --config ws2tcp-local.toml
```

命令行参数会覆盖配置文件中的值：

```bash
cargo run -- --config ws2tcp-local.toml --listen 127.0.0.1:9000
```

示例配置文件见 [`examples/ws2tcp-local.toml`](examples/ws2tcp-local.toml)。
也可以将同一模板打印到 stdout，且不启动代理：

```bash
ws2tcp-local --generate-config > ws2tcp-local.toml
```

自定义域名规则文件每行一个 Squid `dstdomain` 条目，空行和 `#` 注释会被忽略：

```text
# One Squid dstdomain entry per line.
.paypal.com
.paypalobjects.com
.googleadservices.com
```

相对路径形式的 `custom_domain_rules` 会按配置文件所在目录解析。在 `auto` 模式下，
该文件修改后会在下一次规则刷新时生效，前提是文件修改时间发生变化。

也可以直接通过命令行参数指定同一个文件：

```bash
cargo run -- --gateway wss://example.com --custom-domain-rules custom-domains.txt
```

代理模式也可以通过命令行指定。`auto` 是默认值，会加载规则，并让未命中域名
直连。使用 `global` 会将所有请求通过 gateway，并跳过 gfwlist 下载：

```bash
cargo run -- --gateway wss://example.com --proxy-mode global
```

在 Unix 上，用 `--control <PATH>` 启动代理后，可以用
`ws2tcp-local config --control <PATH>` 查看和修改运行中进程的设置：

子命令（`netstat`、`config`、`reset-quic`）省略 `--control` 时默认使用
`$XDG_RUNTIME_DIR/ws2tcp-local.sock`，代理用这个路径启动时可以不写。macOS 没有
`$XDG_RUNTIME_DIR`，默认改用 `~/Library/Application Support/ws2tcp-local/ws2tcp-local.sock`
（该目录需已存在，配置文件放在那里时就有）：

```bash
ws2tcp-local config get --control "$XDG_RUNTIME_DIR/ws2tcp-local.sock"            # 全部设置
ws2tcp-local config get mode --control "$XDG_RUNTIME_DIR/ws2tcp-local.sock"
ws2tcp-local config set mode direct --control "$XDG_RUNTIME_DIR/ws2tcp-local.sock"
ws2tcp-local config set mode global --control "$XDG_RUNTIME_DIR/ws2tcp-local.sock"   # 或 auto
ws2tcp-local config set http3 on --control "$XDG_RUNTIME_DIR/ws2tcp-local.sock"      # off、on 或 only
```

使用 `--proxy-mode direct` 或 TOML `proxy_mode = "direct"` 可保留本地监听并绕过网关。
启动时跳过网关认证和规则下载。切换只影响新连接，已配置的 TCP 上游代理仍然生效。
TUN 撤销全局路由，保留 Fake-IP 网段以处理缓存地址。系统直接发出的流量不经过本地代理。

`mode` 为 `auto`、`global` 或 `direct`。切换到 `auto` 时会先下载规则，加载完成前保持当前模式；
如果加载失败，未命中域名将直连。`http3` 为 `off`、`on`（先走 HTTP/3，失败回落到 TCP）或 `only`（不回退），
对新建隧道生效；gateway 不是 `wss://` 或设置了上游代理时会被拒绝。修改会记录到日志，不会写回配置文件。
`ws2tcp-local reset-quic --control <PATH>` 会丢弃缓存的 HTTP/3 连接，下一条隧道将重新
建立连接。不再处理 `SIGUSR1` 和 `SIGUSR2`。Windows 不支持 control socket。

对于 `wss://` gateway，默认会校验 TLS 服务器证书。如果需要连接使用不受
信任证书的 gateway（例如开发环境中的自签名证书），可以显式开启不安全模式：

```bash
cargo run -- --gateway wss://example.com --insecure
```

或在 TOML 配置文件中设置：

```toml
insecure = true
```

## 直连失败后的域名学习

学习默认关闭。将 `proxy_mode` 放在 TOML 顶层，把下面的 `[learning]` 表放到文件末尾。
文件路径相对配置目录，服务账号需要有写权限。请为每个实例指定独立文件。

```toml
proxy_mode = "auto"

[learning]
enabled = true
fallback = true
direct_timeout_secs = 3
min_failures = 3
gateway_success_rate = 0.8
window_hours = 24
expire_days = 7
file = "learned-domains.json"
```

HTTP、SOCKS5 和 TUN 的 TCP 请求共用学习逻辑。TUN 默认使用全局模式，学习时请显式选择
`auto` 并让客户端使用 TUN DNS。使用 Unix 控制套接字时，在一个终端启动服务，在另一个终端查询。
自定义套接字路径需在每条命令后加 `--control PATH`。

```bash
ws2tcp-local --config ws2tcp-local.toml --control "$XDG_RUNTIME_DIR/ws2tcp-local.sock"
```

```bash
ws2tcp-local learn list
ws2tcp-local learn stats
ws2tcp-local learn export > candidates.txt
```

- `list` 按域名和端口列出有直连失败的记录。默认统计最近 24 小时。直连失败和回退尝试各至少 3 次、
  直连成功率低于 20%、回退成功率至少 80% 且收到过数据时，才列为候选。
  `export` 每行输出一个去重域名，省略端口。请人工审核后再合并进自定义规则，程序不会自动改规则。
- 只在 `auto` 下直连建连超时、连接重置、网络不可达或 DNS 失败时回退一次。
  直连等待上限取 `direct_timeout_secs` 与 `connect_timeout_secs` 的较小值。连接被拒绝只统计。
  已经传输业务数据的请求不重试。UDP、纯 IP、常见内网名称、解析到私有地址的域名及配置了上游代理的连接不参与学习。
- 网关返回第一个非空数据帧才计为成功，不能据此判断 HTTP 状态。连接结束仍无数据计为失败。
  回退可能把本地未解析成功的名称发送给网关，设置 `fallback = false` 可仅记录直连结果。
- 本地 JSON 含成功和失败的域名、端口、时间和结果，不保存业务内容。最多保留最近 50,000 条，
  启动和写入时淘汰过期记录。运行 `ws2tcp-local learn clear` 可清空历史。

## 上游代理

如果本机只能通过另一个代理服务器访问网络（例如在公司网络中），可用
`--upstream-proxy` 指定：

```bash
cargo run -- --gateway wss://example.com \
  --upstream-proxy socks5h://127.0.0.1:1080
```

或在 TOML 配置文件中设置：

```toml
upstream_proxy = "http://user:pass@proxy.example:3128"
```

支持的协议：`http://`（HTTP 代理，使用 `CONNECT`）、`socks5h://`（SOCKS5 代理，
由代理解析域名）、`socks5://`（先在本地解析域名）。`user:pass@` 认证信息
可选，其中的特殊字符需要百分号编码。端口默认为：`http://` 80，SOCKS5 协议 1080。

所有出口连接都会经过它：访问 gateway 的隧道、启动时的健康检查和 token 登录，
被路由规则判定为直连的请求（由代理代为连接），以及规则列表的下载。设置后不会读取
代理环境变量（`HTTP_PROXY`、`ALL_PROXY` 等）。日志只显示代理地址，不显示认证信息；
但命令行和配置文件会以明文保存认证信息，请限制其访问权限。传入空值
`--upstream-proxy ""` 可关闭配置文件中设置的代理。

## 参数

```text
--generate-config       将 TOML 配置模板打印到 stdout 后退出
--config <PATH>        TOML 配置文件路径。命令行参数会覆盖配置文件值
--listen <ADDR>        本地代理监听地址。默认值：127.0.0.1:3128
--socks-listen [<ADDR>]
                       额外监听一个本地 SOCKS5（socks5h）代理。不带值时使用
                       127.0.0.1:1080；不传该参数则不启动 SOCKS5 监听
--gateway <URL>        ws:// 或 wss:// ws2tcp-router 基础 URL。
                       除非由 --config 提供，否则必填
--basic-auth <USER:PASS>
                       远端 WebSocket 网关的 HTTP Basic 认证信息。
                       未提供时会回退到 WS2TCP_LOCAL_BASIC_AUTH
--auth-mode <MODE>     向 gateway 认证的方式，同一时间只用一种：
                       token（不做健康检查，登录一次获取 access token）
                       或 basic（健康检查，然后每个连接发送 Basic 认证；仅为兼容，
                       将被淘汰）。默认值：token
--buffer-size <BYTES>  TCP 读取缓冲区大小。默认值：16384
--log-level <FILTER>   日志过滤器，会覆盖 RUST_LOG。例如：ws2tcp_local=debug
--custom-domain-rules <PATH>
                       自定义域名规则文件，每行一个 Squid dstdomain 条目
--rule-refresh-interval-secs <SECONDS>
                       规则列表刷新间隔，单位为秒。默认值：60
--proxy-mode <MODE>    代理模式：auto、global 或 direct。默认值：auto
--insecure             跳过远端 WebSocket gateway 的 TLS 服务器证书校验。
                       默认：关闭
--http3 [<MODE>]       gateway 隧道使用 HTTP/3（QUIC 上的 WebSocket，RFC 9220）
                       的方式：off、on（失败时回退到 TCP 上的 HTTP/1.1）或 only
                       （不回退，失败则隧道失败）。省略取值时为 on。需要 wss://
                       gateway；only 还不能使用 --upstream-proxy。默认：off
--control <PATH>       在该 Unix socket 上提供 HTTP/3 连接快照，供
                       `ws2tcp-local netstat --control <PATH>` 查看。默认：不启用
--upstream-proxy <URL> 让所有出口连接经过代理服务器：http://、socks5h:// 或
                       socks5:// URL，可带 user:pass@。默认：不使用
```

子命令：

```text
netstat --control <PATH> [--json] [--watch <SECONDS>]
                       查看以 --control 启动的运行中代理的 HTTP/3 连接
config get [mode|http3] --control <PATH>
                       查看运行中代理的某项设置，省略则显示全部
config set <mode|http3> <VALUE> --control <PATH>
                       修改运行中代理的设置：mode auto|global|direct，http3 off|on|only
reset-quic --control <PATH>
                       丢弃运行中代理缓存的 HTTP/3 连接
```

## 许可证

MIT。见 [`LICENSE`](LICENSE)。
