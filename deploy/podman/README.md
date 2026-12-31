# Debian 13 上的 Podman 网关

本目录针对原虚拟机的 IPv4 WireGuard 网关。使用 Rootless Podman 和 pasta 独立网络，指定容器接口名为 eth0，容器独占 wg0、tun0 和策略路由表 20265。不要改为 host 网络。宿主机需要支持 WireGuard、TUN 和 nftables。无需发布 DNS 端口，WireGuard 通过主动连接和 PersistentKeepalive 维持映射。

## 构建与测试

在本目录运行，需安装 Rust 工具链、podman、passt、uidmap、iproute2、wireguard-tools、nftables、util-linux、mawk、ca-certificates 和 dnsutils。脚本从本机复制受信任的可执行文件、动态库和 CA 证书，系统更新后应重新构建。镜像只适用于构建机架构。

```sh
./build.sh
./smoke.sh
```

测试使用临时密钥，无真实对端。启动时会联网加载域名规则。测试检查 TUN 路由、NAT 表和 DNS 响应。

## 用户级部署

本机使用 guofang 用户。以下命令均以部署用户运行。确认已分配 subordinate UID/GID、可读写 /dev/net/tun，且 podman info 显示 rootless 为 true。需要开机自动启动时检查 linger，未开启时可运行 loginctl enable-linger "$USER"（可能需要管理员授权）。

```sh
loginctl show-user "$USER" -p Linger
podman unshare cat /proc/self/gid_map
```

在仓库外的私有目录 ~/.config/ws2tcp-gateway 准备 wg0.conf、local.toml 和 custom-domains.txt。目录权限 0700，文件权限 0600。仅支持单个 IPv4 对端、单个 Address 和 wg setconf 支持的字段。对端 AllowedIPs 为 192.168.200.0/24，PersistentKeepalive 为 25。网关固定地址 192.168.200.6/24，修改时需同步调整 start.sh 和 gateway.nft。规则路径为 /etc/ws2tcp/custom-domains.txt。

首次创建用户卷时执行以下命令。使用 podman unshare 设置容器内的组号 994，避免直接使用宿主机同号组。WireGuard 私钥仅容器内 root 可读，ws2tcp-local 以 UID/GID 994 读取代理配置。

```sh
(
    set -e
    cd ~/.config/ws2tcp-gateway
    podman volume create ws2tcp-config
    v=$(podman volume inspect -f '{{.Mountpoint}}' ws2tcp-config)
    podman unshare chgrp 994 "$v"
    chmod 0750 "$v"
    install -m600 wg0.conf "$v/"
    podman unshare install -g994 -m640 local.toml custom-domains.txt "$v/"
)
```

从系统级服务迁移时，先核对新卷与原卷内容，停止使用相同密钥的旧网关并移走旧的系统级 Quadlet，再启动用户服务。保留旧配置直到新服务验证通过。用户级 Quadlet 通过 default.target 启动。

```sh
install -Dm644 ws2tcp-gateway.container ~/.config/containers/systemd/ws2tcp-gateway.container
systemctl --user daemon-reload
systemctl --user restart ws2tcp-gateway
systemctl --user status ws2tcp-gateway
podman exec ws2tcp-gateway wg show wg0
podman exec ws2tcp-gateway ip rule
```

在 WireGuard 客户端的 `[Interface]` 中设置 `DNS = 198.18.0.2`，并确保网关对端的 `AllowedIPs` 包含 `198.18.0.0/15`。升级前请将原来使用 `192.168.200.6` 的客户端迁移到新地址。网关不再监听 wg0 的 53 端口。TUN 直接处理 TCP 和 UDP DNS 查询，启动参数 `--fake-ip-family ipv4` 仅对代理域名的 AAAA 查询返回 NOERROR 空应答。直连域名的 A 和 AAAA 查询均转发给容器上游 DNS，客户端可用自身的 IPv6 网络直连。部分上游对 DNS Cookie 返回 FORMERR，可用 +nocookie 验证普通查询。

```sh
dig @198.18.0.2 www.google.com A +short
dig @198.18.0.2 www.google.com AAAA +tcp +noall +comments
dig @198.18.0.2 www.baidu.com A +nocookie +short
```

客户端需将 198.18.0.0/15 经 WireGuard 路由到此网关。发起代理连接后，在部署机运行以下命令检查转发计数。

```sh
podman exec ws2tcp-gateway nft list chain ip ws2tcp client
```

遇到 WireGuard 握手正常但 DNS 超时的情况，可参考 [TUN 读取停滞排查记录](../../docs/tun-stall-2026-12-29.md)，在重启前采集丢包计数和 TRACE 日志。

## 更新与停用

修改源目录不会自动更新卷。以更新规则为例，重新导入并重启服务。重建容器会保留卷。

```sh
v=$(podman volume inspect -f '{{.Mountpoint}}' ws2tcp-config)
podman unshare install -g994 -m640 ~/.config/ws2tcp-gateway/custom-domains.txt "$v/"
systemctl --user restart ws2tcp-gateway
```

停用时先停止服务，再移走 Quadlet。确认容器停止后才能启用使用同一密钥的其他网关。

```sh
systemctl --user stop ws2tcp-gateway
mv ~/.config/containers/systemd/ws2tcp-gateway.container ~/.config/containers/systemd/ws2tcp-gateway.container.disabled
systemctl --user daemon-reload
```
