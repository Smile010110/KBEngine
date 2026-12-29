# KBEngine Rust SDK

`kbcmd --clientsdk=rust` 根据服务端已加载的实体、组件、数据类型和消息表生成独立的 `kbe_sdk` crate。它使用 Rust 2021 和标准库，无需 Godot、Python 运行时或第三方 Rust 依赖。已在 Windows x64、Rust 1.85 上验证。

## 生成

先编译与服务端同一版本的 `kbcmd`。以下 PowerShell 命令在引擎仓库根目录执行。将 `$assets` 指向包含 `entities.xml` 的业务目录。

```powershell
$env:KBE_ROOT = (Get-Location).Path
$assets = (Resolve-Path .\base_assets).Path
$env:KBE_RES_PATH = "$env:KBE_ROOT\kbe\res\;$assets\;$assets\res\"
$env:KBE_BIN_PATH = "$env:KBE_ROOT\kbe\bin\server\"
$env:KBE_VENV_PATH = "$assets\.venv\Lib\site-packages"
$out = "$env:KBE_ROOT\kbe\src\out\rust-sdk\kbe_sdk"
New-Item -ItemType Directory -Force (Split-Path $out) | Out-Null
& "$env:KBE_BIN_PATH\kbcmd.exe" --clientsdk=rust --outpath="$out"
if ($LASTEXITCODE -ne 0) { throw "Rust SDK generation failed" }
cargo check --offline --manifest-path "$out\Cargo.toml"
```

Linux 使用冒号分隔资源路径，执行 `kbcmd --clientsdk=rust --outpath=/path/to/kbe_sdk`。生成步骤本身不需要 Cargo。新建服务端资产的 `scripts/gensdk.bat` 和 `scripts/gensdk.sh` 也会生成 Rust SDK。

**生成器会清空并重建整个输出目录。** 首次请选择不存在的目录或空目录。再次生成时会检查 `Cargo.toml` 首行的生成标记。不要将手写源码、项目根目录或需要保留的数据放入该目录。修改实体定义、协议、别名开关或版本后，重新生成并确保服务端加载相同定义。

## 引用

在调用方的 `Cargo.toml` 中填写生成目录相对于调用方的路径。

```toml
[dependencies]
kbe_sdk = { path = "../kbe_sdk" }
```

`src/schema.rs` 中的声明可用来查看实体、属性、回调和 RPC 签名。`schema::types` 包含自定义类型。Rust 关键字会追加下划线，规范化重名会在清空旧 SDK 之前报错。基础类型别名共享底层 Rust 类型。`STRING` 是 NUL 结尾的字符串，`UNICODE` 使用 `Unicode(String)`，`BLOB` 和 Python 对象按原始字节传输，SDK 不执行 Python 反序列化。固定字典按定义顺序读写。标量、字符串及向量可使用服务端声明的初始值，复合类型以 Rust 默认值初始化，随后由服务端快照更新。

## TCP 会话

`Client::login` 阻塞完成 Loginapp 登录、跳转和 Baseapp 握手，发出 Baseapp 登录请求后返回。请在网络任务中调用。持续调用 `poll` 驱动心跳和事件分发，超时会返回 `Ok(None)`。登录参数中的客户端类型和附加数据由项目决定，下面使用 MINI 类型 7。区服查询、选角和 Godot 节点交互由调用方处理。

```rust
use kbe_sdk::{Client, Event};
use std::{io, net::SocketAddr, time::Duration};

fn connect(addr: SocketAddr, user: &str, password: &str, extra: &[u8]) -> io::Result<Client> {
    let mut client = Client::login(addr, 7, user, password, extra)?;
    loop {
        if let Some(Event::EnterWorld(id)) = client.poll(Duration::from_millis(50))? {
            if client.world.player == Some(id) {
                return Ok(client);
            }
        }
    }
}
```

收到 `Proxy` 表示本地代理已建立。视野内其他实体也会触发 `EnterWorld`。进入世界后仍需持续轮询。`client.world.entities[&id].state` 保存最新实体状态，`Updated` 提供变动的属性名和组件名。`Event::Raw` 保留未由运行时处理的引擎消息。拒绝登录或踢出时可从 `io::Error::get_ref()` 向下转换到 `Rejected`，通过 `server_error(code)` 查询错误描述。

以下示例仅适用于包含对应玩家与技能定义的项目。

```rust
use kbe_sdk::{schema::Player, Callback, Client, Event};
use std::io;

fn cast(client: &mut Client, eid: i32, request: u32, skill: u32, target: i32) -> io::Result<()> {
    let rpc = Player::Cell::new(eid).client_cast_skill(request, skill, target)?;
    client.send(&rpc)
}

fn on_event(event: Event) {
    if let Event::Callback(eid, None, Callback::Player(Player::Callback::on_skill_cast_result(result))) = event {
        println!("entity={eid} request={} result={}", result.request_id, result.result_code);
    }
}
```

Base 方法使用 `Player::Base::new(eid)`。组件方法用组件模块的 `Base::component(eid, property_uid)` 或 `Cell::component`，其中组件属性 UID 可从宿主的关联常量取得，例如 `Player::State::motion`。`move_entity` 的方向顺序为 roll、pitch、yaw，单位为弧度。断线后可主动调用 `relogin(password)`，新连接会清理旧视野并接收完整重放，成功时产生 `Relogged`。调用方决定重试策略。

## 范围与验证

当前内置传输为明文 TCP，未实现 KCP、WebSocket、Blowfish 和 Godot 绑定。仅在可信链路使用，登录凭据会明文传输。握手核对引擎版本、脚本版本和实体摘要，协议摘要按现有客户端兼容策略保留供诊断。每帧上限 16 MiB，数组和字节串最多 1,000,000 项。单独接入传输层时，可使用 `frame`、`read_frame`、`Rpc::bytes` 和 `World::dispatch`。

在引擎仓库根目录运行定向测试，需 Python、Cargo 和本机链接工具链。测试通过临时资产和本机回环 TCP 服务验证协议，无需启动游戏集群。

```powershell
python -B kbe/src/tests/rust_sdk/run.py kbe/bin/server/kbcmd.exe
```
