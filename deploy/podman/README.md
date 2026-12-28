# Debian 13 上的 Podman 网关

本目录针对原虚拟机的 IPv4 WireGuard 网关。使用 rootful Podman 默认桥接网络，容器独占 wg0、tun0 和策略路由表 20265。不要改为 host 网络。宿主机需要支持 WireGuard、TUN 和 nftables。无需发布 DNS 端口，WireGuard 通过主动连接和 PersistentKeepalive 维持映射。

## 构建与测试

在本目录运行，需安装 Rust 工具链、podman、iproute2、wireguard-tools、dnsmasq-base、nftables、util-linux、mawk、ca-certificates 和 dnsutils。脚本从本机复制受信任的可执行文件、动态库和 CA 证书，系统更新后应重新构建。镜像只适用于构建机架构。

```sh
./build.sh
./smoke.sh
```

测试使用临时密钥，无真实对端。启动时会联网加载域名规则。测试检查 TUN 路由、NAT 表和 DNS 响应。

## 配置与切换

在仓库外准备 /etc/ws2tcp-gateway 目录，属主 root，组号 994，权限 0750。确认宿主机该组没有不受信任的成员。

- wg0.conf 使用原 WireGuard 配置，root 所有，0600。仅支持 Address 和 wg setconf 支持的字段。单个 IPv4 对端，AllowedIPs 为 192.168.200.0/24，PersistentKeepalive 为 25。脚本固定地址 192.168.200.6/24，修改时需同步调整 start.sh 和 gateway.nft。
- local.toml 和 custom-domains.txt 使用原代理配置，root 所有，组号 994，0640。容器内规则路径为 /etc/ws2tcp/custom-domains.txt。

首次部署时创建命名卷并导入配置。以下命令只用于新卷。

```sh
sudo podman volume create ws2tcp-config &&
  sudo cp -a /etc/ws2tcp-gateway/. "$(sudo podman volume inspect -f '{{.Mountpoint}}' ws2tcp-config)/"
```

容器将 ws2tcp-config 只读挂载到 /etc/ws2tcp。导入后原目录仅作备份，修改它不会影响服务。更新配置时在宿主机上编辑卷内对应文件，保持上述权限，然后重启服务。重建容器会保留命名卷。

```sh
volume_dir=$(sudo podman volume inspect -f '{{.Mountpoint}}' ws2tcp-config)
sudoedit "$volume_dir/custom-domains.txt"
sudo systemctl restart ws2tcp-gateway
```

先关闭使用相同密钥的旧网关，再执行以下命令。Quadlet 在开机时自动启动。

```sh
sudo install -Dm644 ws2tcp-gateway.container /etc/containers/systemd/ws2tcp-gateway.container
sudo systemctl daemon-reload
sudo systemctl restart ws2tcp-gateway
sudo podman exec ws2tcp-gateway wg show wg0
sudo podman exec ws2tcp-gateway ip rule
dig @192.168.200.6 www.google.com A +short
dig @192.168.200.6 www.baidu.com A +nocookie +short
```

dnsmasq 将请求转发到 198.18.0.2 并过滤 AAAA。直连域名使用容器继承的上游 DNS。当前宿主机上游对带 DNS Cookie 的请求返回 FORMERR，使用 dig +nocookie 可验证普通查询。客户端还需要将 198.18.0.0/15 经 WireGuard 路由到此网关。使用客户端发起连接后，通过以下命令检查转发计数。

```sh
sudo podman exec ws2tcp-gateway nft list chain ip ws2tcp client
```

## 回滚

停止容器并移走 Quadlet 后再启动原虚拟机，避免同一身份同时在线。

```sh
sudo systemctl stop ws2tcp-gateway
sudo mv /etc/containers/systemd/ws2tcp-gateway.container /etc/containers/systemd/ws2tcp-gateway.container.disabled
sudo systemctl daemon-reload
```
