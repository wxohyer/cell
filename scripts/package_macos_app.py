#!/usr/bin/env python3
"""构建并原子发布本地 macOS 开发用 .app(ad-hoc 临时签名)。

用途
----
在 macOS 上把 Cargo 构建出的 GUI 可执行文件打包成标准 `.app` 开发包，
以 ad-hoc(临时)签名完成本地签名，并通过原子重命名一次性发布。
仅用于本机开发 / QA:不走 Apple 开发者证书、公证(notarization)与分发流程。

支持两种包(位置参数 `package`):
  * cell_editor —— Cell Editor 桌面端;可用 --project/--access/--automation-write
    预置启动时直接打开的项目(经 Info.plist 的 LSEnvironment 传入)。
  * cell        —— Cell 播放器;可用 --cellapp 内嵌一个已验证的 .cellapp 作品，
    生成双击即打开该作品的独立"作品 App"(--app-name 指定显示名)。
    --widget-features 可显式加入可选控件，缺省不启用;脚本不会猜测作品所需控件。

整体流水线(见 main):
  1. 解析并校验命令行参数(parser / validate_options);
  2. cargo metadata 取得 target 目录与版本号;
  3. 构建嵌套的 cell-function-runner 帮助进程并先行签名
     (prepare_function_helper)，其 sha256 经环境变量
     CELL_FUNCTION_HELPER_SHA256 钉入主 App 构建，由 build.rs 固化为运行期
     校验依据——App 只接受与清单一致的签名帮助进程;
  4. cargo build 出主可执行文件;
  5. 生成 Info.plist 与构建元数据 cell-dev-build.json;
  6. publish_bundle:在目标旁的私有 staging 目录组装完整新包 → 签名 →
     校验 → renameatx_np 原子发布(新建用 RENAME_EXCL 独占创建;--update
     用 RENAME_SWAP 与旧包原子交换)。发布点之前任何失败都不会触碰旧 App。

安全模型要点:
  * 所有外部输入(--cellapp、--project、--output、旧包)都做符号链接/类型/
    大小校验，并在读取前后比对文件指纹，防 TOCTOU(检查时与使用时被掉包);
  * .cellapp 合法性的最终裁决者是真实运行时本身:用将被打包的二进制执行
    `--verify` 做只读验证，本脚本绝不自行判定或"授予"作品合法性;
  * --update 只更新本脚本创建并管理的包:先验证旧包身份、签名与受管资源，
    并要求旧包在整个打包期间指纹不变，否则放弃发布;
  * 用户后来放进包内的非受管文件以硬链接保留;受管文件一律重新复制，
    旧包字节绝不进入新签名。
"""
import argparse
import contextlib
import ctypes
import dataclasses
import datetime
import hashlib
import json
import os
import plistlib
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import time
from pathlib import Path

# ============================================================================
# 全局常量与路径约定
# ============================================================================

# 仓库根目录(本脚本位于 <repo>/scripts/ 下，向上一级即根)。
ROOT = Path(__file__).resolve().parents[1]
# 可打包目标:命令行包名 -> (App 显示名, Cargo bin 名)。
APPS = {'cell_editor': ('Cell Editor', 'cell_editor_desktop'),
        'cell': ('Cell', 'cell')}
# 写入构建元数据的 managed_by 标识:--update 据此确认旧包由本脚本创建，
# 拒绝接管外来或手工拼装的 .app。
MANAGER = 'cell.package_macos_app'
# 构建元数据在包内的固定位置(相对 .app 根;受管资源之一)。
BUILD_METADATA = Path('Contents/Resources/cell-dev-build.json')
# 内嵌作品在包内的固定位置(相对 .app 根)。
EMBEDDED_PROJECT = Path('Contents/Resources/Project.cellapp')
# 外部共享内容目录(字体/环境/模板/示例/内置包)在包内的固定位置。
CONTENT_ROOT = Path('Contents/Resources/cell_content')
CONTENT_MANIFEST = CONTENT_ROOT / 'manifest.json'
# 与 Rust 侧 cell_release::ReaderLimits::default().max_package_bytes 一致;
# 完整格式、profile 与解码数据预算仍由真实二进制在执行时强制校验。
MAX_CELLAPP_BYTES = 2 * 1024 * 1024 * 1024
# Cell 独立运行器的公开控件特性;与 app/cell/Cargo.toml 的转发入口对应。
# 不接收任意 Cargo 特性串，避免绕过本脚本的目标范围或误将拼写错误打进包。
WIDGET_FEATURES = frozenset({
    'border-beam', 'color-picker', 'date-picker', 'time-picker',
    'math-formula', 'inspector', 'floating-window', 'retainer', 'descriptions', 'all-widgets',
})
# 仅用于 Native App 打包:不改变 workspace 的 Debug/perf 与 Web 构建。
# release 打包时通过环境变量临时覆盖 Cargo profile(缩减体积、提升性能)，
# 不改动 Cargo.toml。
RELEASE_PROFILE_DEFAULTS = {
    'CARGO_PROFILE_RELEASE_DEBUG': '0',          # 不生成调试信息
    'CARGO_PROFILE_RELEASE_STRIP': 'symbols',    # 剥离符号表
    'CARGO_PROFILE_RELEASE_LTO': 'thin',         # 瘦 LTO 链接期优化
    'CARGO_PROFILE_RELEASE_CODEGEN_UNITS': '1',  # 单代码生成单元(更优优化)
}


def build_environment(release, inherited=None):
    """构造 cargo 构建环境:release 模式下补齐 profile 覆盖项缺省值。

    一律用 setdefault 写入——调用方/用户已设置的同名环境变量优先，
    这里只提供缺省。inherited 便于测试注入一份受控环境而不污染 os.environ。
    """
    environment = dict(os.environ if inherited is None else inherited)
    if release:
        for key, value in RELEASE_PROFILE_DEFAULTS.items():
            environment.setdefault(key, value)
    return environment


# 嵌套帮助进程(在沙箱内运行蓝图函数的独立可执行文件)及其清单的包内位置。
FUNCTION_HELPER = Path('Contents/Helpers/cell-function-runner')
FUNCTION_MANIFEST = Path('Contents/Resources/cell-function-helper.json')


class PackagingError(ValueError):
    """无法安全地创建或更新包时抛出。"""
    # 所有"安全起见拒绝继续"的情况统一抛此异常，main 捕获后经
    # argparse 的 p.error 以退出码 2 报告。


@dataclasses.dataclass(frozen=True)
class EmbeddedProject:
    """一个已通过校验、等待内嵌的 .cellapp 作品的身份快照(不可变)。

    source  源文件绝对路径;sha256/bytes 为内容身份，
    打包全程(校验前/后，复制前/后)反复与该快照比对。
    """
    source: Path
    sha256: str
    bytes: int

    def receipt(self):
        """生成写入构建元数据的"内嵌作品回执"，--update 时据此核对旧包。"""
        return {'relative_path': str(EMBEDDED_PROJECT),
                'sha256': self.sha256, 'bytes': self.bytes}


def validate_app_name(name):
    """校验 App 显示名:它将直接成为 .app 文件名与 CFBundleName。

    拒绝:空/首尾空白、'.'/'..'、路径分隔符与冒号、Unicode 行分隔符
    (NEL/LS/PS，会被 Finder 等当换行)、控制字符，以及超过 200 个
    UTF-8 字节的超长名——保证结果是安全的单级文件名。
    """
    if (not name or name != name.strip() or name in ('.', '..')
            or any(character in '/\\:\u0085\u2028\u2029' or ord(character) < 32
                   or ord(character) == 127 for character in name)
            or len(name.encode('utf-8')) > 200):
        raise PackagingError('--app-name must be a safe, nonempty single filename (at most 200 UTF-8 bytes)')
    return name


def normalize_widget_features(value):
    """校验 Cell 控件特性串，排序去重供 Cargo argv 与构建回执共用。"""
    if value is None or not value.strip():
        return ()
    features = [feature.strip() for feature in value.split(',')]
    unknown = sorted(set(features).difference(WIDGET_FEATURES))
    if unknown:
        raise PackagingError('--widget-features accepts only comma-separated names from: '
                             + ', '.join(sorted(WIDGET_FEATURES)))
    return tuple(sorted(set(features)))


def file_stamp(info):
    """文件身份指纹五元组:(设备, inode, 大小, mtime_ns, ctime_ns)。

    任一字段变化都视为文件已被替换/改动，用于 TOCTOU 防护比对。
    """
    return info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns


# ============================================================================
# .cellapp 内嵌作品:打开、流式哈希、一致性核对
# ============================================================================

@contextlib.contextmanager
def open_cellapp(path):
    """以有界方式打开常规文件，不跟随末级符号链接。

    防符号链接/掉包的打开流程:
      1. lstat 预检:必须是常规文件、后缀为 .cellapp、大小在 (0, 2 GiB];
      2. os.open 带 O_NOFOLLOW:最后一级若是符号链接则直接失败，
         关闭"预检通过后被换成链接指向他处"的窗口;O_NONBLOCK 避免
         意外卡在特殊文件上;
      3. 打开后 fstat 与预检指纹比对，确认拿到的就是刚才检查的文件;
      4. 读完后(yield 返回时)再次比对 fd 与路径两处指纹，
         确保整个读取期间源未被替换。
    """
    path = Path(path)
    before = path.lstat()
    if path.suffix != '.cellapp' or not stat.S_ISREG(before.st_mode):
        raise PackagingError('--cellapp must be a regular, non-symlink .cellapp file')
    if not 0 < before.st_size <= MAX_CELLAPP_BYTES:
        raise PackagingError('--cellapp must contain 1 byte to 2 GiB')
    descriptor = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(descriptor, 'rb') as source:
        opened = os.fstat(source.fileno())
        if not stat.S_ISREG(opened.st_mode) or file_stamp(opened) != file_stamp(before):
            raise PackagingError('embedded project changed while opening its source')
        yield source
        if (file_stamp(os.fstat(source.fileno())) != file_stamp(opened)
                or file_stamp(path.lstat()) != file_stamp(opened)):
            raise PackagingError('embedded project changed while reading its source')


def stream_cellapp(source, destination=None):
    """流式读取作品:边读边累计 sha256，可同时写入 destination。

    哈希与复制一遍完成;读取中再次封顶 2 GiB，防御预检之后文件被
    追加放大。返回 (hex sha256, 总字节数)。
    """
    value, size = hashlib.sha256(), 0
    for chunk in iter(lambda: source.read(1024 * 1024), b''):
        size += len(chunk)
        if size > MAX_CELLAPP_BYTES:
            raise PackagingError('embedded project exceeds 2 GiB while reading')
        value.update(chunk)
        if destination is not None:
            destination.write(chunk)
    return value.hexdigest(), size


def describe_cellapp(path):
    """建立作品身份快照(绝对路径 + sha256 + 大小)。

    用 expanduser+absolute 展开为绝对路径但不 resolve——符号链接
    由 open_cellapp 负责拒绝，这里若 resolve 反而会掩盖链接存在。
    """
    path = Path(path).expanduser().absolute()
    with open_cellapp(path) as source:
        sha256, size = stream_cellapp(source)
    return EmbeddedProject(path, sha256, size)


def require_same_cellapp(expected):
    """重新描述源文件并与既有快照比对，不一致即拒绝。

    用于"运行时校验前后""复制前后"等关键节点，确认源未被中途改动。
    """
    actual = describe_cellapp(expected.source)
    if actual.sha256 != expected.sha256 or actual.bytes != expected.bytes:
        raise PackagingError('embedded project source changed during packaging')


def verify_cellapp(binary, project):
    """使用真实打包运行时的只读验证;脚本绝不自行授予合法性。"""
    # 以将被打包的真实二进制执行 --verify:格式/预算校验在运行库内部，
    # 脚本只调用、不实现、不放宽;验证失败时 check=True 直接抛错中止。
    subprocess.run([str(binary), '--verify', str(project)], check=True)


def copy_cellapp(project, destination):
    """把作品复制进 staging 并全程核对内容身份。"""
    # 绝不硬链接或覆盖来自旧包的文件:独占新建('xb')的文件必须拥有
    # 自己的字节，才有资格进入本次签名。复制后再回核一次源文件，
    # 排除复制期间源被改动。
    with open_cellapp(project.source) as source, destination.open('xb') as output:
        sha256, size = stream_cellapp(source, output)
    if sha256 != project.sha256 or size != project.bytes:
        raise PackagingError('embedded project source changed during copy')
    require_same_cellapp(project)


# ============================================================================
# 命令行接口与参数校验
# ============================================================================

def parser():
    """定义命令行接口;跨参数的语义校验集中在 validate_options。"""
    result = argparse.ArgumentParser(description=__doc__)
    # 位置参数:打包目标(cell_editor / cell)，缺省 cell_editor。
    result.add_argument('package', choices=APPS, nargs='?', default='cell_editor')
    # release 构建(叠加 RELEASE_PROFILE_DEFAULTS 的体积/性能优化)。
    result.add_argument('--release', action='store_true')
    # 离线构建:cargo --offline，配合 --locked 保证不触网、依赖可复现。
    result.add_argument('--offline', action='store_true', help='Use Cargo offline with --locked')
    # 更新模式:允许替换已存在的、且由本脚本管理的包。
    result.add_argument('--update', action='store_true', help='Update a verified managed bundle')
    # 图标主题，对应 icons/assets/app/generated/ 下的明暗两套 icns。
    result.add_argument('--theme', choices=('dark', 'light'), default='light')
    # 输出父目录(缺省见 main 中的默认路径)。
    result.add_argument('--output', type=Path, help='Parent output directory')
    # 自定义 Bundle ID:用于在同一台机器上并存互不影响的 QA 实例。
    result.add_argument('--bundle-id', help='Override the Bundle ID for an isolated QA app')
    # 内嵌作品:生成双击即打开该作品的独立 Cell App(仅 cell 支持)。
    result.add_argument('--cellapp', type=Path, help='Embed a verified .cellapp in a standalone Cell app')
    # 内嵌作品 App 的显示名(影响 .app 文件名与 CFBundleName)。
    result.add_argument('--app-name', help='Embedded project app name (defaults to the .cellapp filename stem)')
    # Cell 可选控件:明确请求后才转发 Cargo features，不根据作品或旧包自动启用。
    result.add_argument('--widget-features', metavar='FEATURE,...',
                        help='Cell only: optional widget features (comma-separated; default: none)')
    # Cell Editor 专属:打包后启动时直接打开的既有 .cell 项目目录。
    result.add_argument('--project', type=Path, help='Existing .cell directory opened by official Startup')
    # 该启动项目的访问级别。
    result.add_argument('--access', choices=('writable', 'read-only'), help='Startup project access')
    # 显式开启本地作者写入:自动化写是敏感能力，必须单独明示，
    # 且只允许作用于已存在的可写项目。
    result.add_argument('--automation-write', action='store_true',
                        help='Explicitly enable local author writes for a writable Startup project')
    return result


def validate_options(args):
    """跨参数语义校验;返回 (bundle_id, 写入 LSEnvironment 的环境变量)。

    附带副作用:--cellapp 存在时立即建立作品身份快照存入
    args.embedded_project，打包全程以该快照为准。
    """
    # 选项与包类型的归属约束。
    if args.package != 'cell' and args.widget_features is not None:
        raise PackagingError('--widget-features is only supported by Cell')
    # 保留原始参数，避免重复校验时把规范列表误当原始字符串再次解析。
    args.requested_widget_features = normalize_widget_features(args.widget_features)
    if args.package != 'cell' and (args.cellapp is not None or args.app_name is not None):
        raise PackagingError('--cellapp and --app-name are only supported by Cell')
    if args.app_name is not None and args.cellapp is None:
        raise PackagingError('--app-name requires --cellapp')
    args.embedded_project = describe_cellapp(args.cellapp) if args.cellapp is not None else None
    if args.embedded_project is not None:
        # 显示名缺省取作品文件名主干;经安全校验后才能用作 .app 文件名。
        args.app_name = validate_app_name(args.app_name if args.app_name is not None else args.cellapp.stem)
        # 内嵌作品的默认 Bundle ID 由内容哈希派生:同一作品重新打包仍是
        # 同一 App 身份(便于 --update)，不同作品天然隔离。
        default_id = 'dev.cell.project.' + args.embedded_project.sha256[:24]
    else:
        default_id = 'dev.cell.' + args.package.replace('_', '-')
    bundle_id = args.bundle_id or default_id
    # CFBundleIdentifier 约定:点分隔的 ASCII 标识段，至少两段。
    if not re.fullmatch(r'[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)+', bundle_id):
        raise PackagingError('--bundle-id must contain dot-separated ASCII identifier parts')
    if args.package == 'cell' and (args.project is not None or args.access or args.automation_write):
        raise PackagingError('--project, --access and --automation-write are only supported by Cell Editor')
    if args.access and args.project is None:
        raise PackagingError('--access requires --project')
    environment = {}
    if args.project is not None:
        # 启动项目必须是已存在的 .cell 目录;这里 resolve(strict=True)
        # 展开为真实绝对路径，随后经 LSEnvironment 烧进 Info.plist——
        # GUI 进程不经 shell，启动环境只能以此方式传递。
        project = args.project.expanduser().resolve(strict=True)
        if not project.is_dir() or project.suffix != '.cell':
            raise PackagingError('--project must be an existing .cell directory')
        environment = {'CELL_PROJECT_PATH': str(project),
                       'CELL_PROJECT_ACCESS': args.access or 'writable'}
    if args.automation_write:
        if args.project is None or args.access == 'read-only':
            raise PackagingError('--automation-write requires an existing writable --project')
        environment['CELL_EDITOR_AUTOMATION_WRITE'] = '1'
    return bundle_id, environment


# ============================================================================
# 完整性原语:哈希、树检查、指纹、签名
# ============================================================================

def digest(path):
    """整文件 sha256 的流式实现(1 MiB 分块，避免大文件一次性入内存)。"""
    value = hashlib.sha256()
    with path.open('rb') as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b''):
            value.update(chunk)
    return value.hexdigest()


def checked_tree(root):
    """在复制、哈希或签名前拒绝符号链接与特殊文件。"""
    # 复制/哈希/签名前的统一树检查:根必须是真实目录(非符号链接)，
    # 树内只允许常规文件与目录——符号链接、fifo、socket、设备文件在
    # 复制与 codesign 下语义都不安全，一律拒绝。
    # rglob 结果排序，保证指纹与复制顺序稳定、可复现。
    if root.is_symlink() or not root.is_dir():
        raise PackagingError(f'{root} must be a real bundle directory, not a symlink')
    paths = [root]
    paths.extend(sorted(root.rglob('*')))
    for path in paths:
        mode = path.lstat().st_mode
        if not (stat.S_ISREG(mode) or stat.S_ISDIR(mode)):
            raise PackagingError(f'bundle contains a symlink or special file: {path}')
    return paths


def fingerprint(root):
    """整棵包树的指纹:每项为 (相对路径, mode, mtime_ns, 大小, sha256)。

    --update 时前后各取一次，用于确认"打包期间旧包未被第三方改动"。
    """
    entries = []
    for path in checked_tree(root):
        info = path.lstat()
        entries.append((str(path.relative_to(root)), info.st_mode, info.st_mtime_ns,
                        info.st_size if path.is_file() else 0,
                        digest(path) if path.is_file() else None))
    return entries


def verify_signature(bundle):
    """codesign --verify --strict:验证签名有效且严格符合信封。"""
    subprocess.run(['codesign', '--verify', '--strict', str(bundle)], check=True)


def prepare_function_helper(target, profile, *, offline=False):
    """先为嵌套帮助进程签名，再对其取哈希、构建钉入该哈希的 App。"""
    # 嵌套帮助进程:蓝图函数的沙箱运行器。先单独构建并签名，再取哈希——
    # 顺序不能反:App 构建把"已签名副本"的 sha256 钉进清单，运行期据此
    # 核对。复制到 function-helper-signed/ 单独存放，避免 cargo 后续
    # 重建覆盖掉已签名的那份字节。
    command = ['cargo', 'build', '--locked', '-p', 'cell_blueprint_function_wasm',
               '--no-default-features', '--features', 'native-process-profiles',
               '--bin', 'cell-function-runner']
    if offline:
        command.append('--offline')
    if profile == 'release':
        command.append('--release')
    subprocess.run(command, cwd=ROOT, check=True, env=build_environment(profile == 'release'))
    directory = target / 'function-helper-signed' / profile
    directory.mkdir(parents=True, exist_ok=True)
    helper = directory / 'cell-function-runner'
    shutil.copy2(target / profile / 'cell-function-runner', helper)
    subprocess.run(['codesign', '--force', '--sign', '-', str(helper)], check=True)
    verify_signature(helper)
    return helper, digest(helper)


def sign_bundle(bundle):
    """对 staging 中的整包做 ad-hoc 签名('-' 即临时签名身份)。"""
    subprocess.run(['codesign', '--force', '--sign', '-', str(bundle)], check=True)


def verify_previous_signature(bundle):
    """--update 前验证旧包:签名有效，且本脚本拥有的受管资源未被篡改。

    分三层:
      1. codesign --ignore-resources:验证代码与 Info.plist。用户可能向
         Resources 放入自有文件，整包资源校验必然失败，故跳过——
         但受管资源绝不跳过，见第 3 步;
      2. 若旧包内嵌过作品/Native 帮助进程，核对其回执/清单与实际内容;
      3. 逐个把受管资源的当前 sha256 与签名信封 files2 中的 hash2 比对，
         任何被替换的受管文件都会在此暴露。
    """
    # 用户自行添加的资源不必出现在旧签名信封中:先正常验证代码与
    # Info.plist，再逐一核对本脚本拥有的资源。
    subprocess.run(['codesign', '--verify', '--strict', '--ignore-resources', str(bundle)], check=True)
    envelope = plistlib.loads((bundle / 'Contents/_CodeSignature/CodeResources').read_bytes())
    if not isinstance(envelope, dict) or not isinstance(envelope.get('files2'), dict):
        raise PackagingError('bundle has an invalid resource signature envelope')
    # 本脚本拥有(受管)的资源清单:图标与构建元数据必查。
    managed = ['Resources/Cell.icns', str(BUILD_METADATA.relative_to('Contents'))]
    build = json.loads((bundle / BUILD_METADATA).read_text())
    project = bundle / EMBEDDED_PROJECT
    if 'embedded_project' in build or project.exists():
        # 回执必须是"恰好这三个字段"——set 相等同时拒绝缺字段与多字段，
        # 防止以额外字段夹带语义;类型与取值范围逐项校验。
        record = build.get('embedded_project')
        if (not isinstance(record, dict) or set(record) != {'relative_path', 'sha256', 'bytes'}
                or record.get('relative_path') != str(EMBEDDED_PROJECT)
                or not isinstance(record.get('sha256'), str)
                or not re.fullmatch(r'[0-9a-f]{64}', record['sha256'])
                or type(record.get('bytes')) is not int
                or not 0 < record['bytes'] <= MAX_CELLAPP_BYTES
                or not project.is_file() or project.is_symlink()):
            raise PackagingError('managed embedded project or its receipt is missing or invalid')
        actual = describe_cellapp(project)
        if actual.sha256 != record['sha256'] or actual.bytes != record['bytes']:
            raise PackagingError('managed embedded project differs from its signed receipt')
        managed.append(str(EMBEDDED_PROJECT.relative_to('Contents')))
    expects_helper = 'native_function_helper' in build
    if expects_helper or (bundle / FUNCTION_MANIFEST).exists() or (bundle / FUNCTION_HELPER).exists():
        # 元数据、清单、实际文件三者对"是否存在帮助进程"必须一致:
        # 任何一方缺失或多余都视为旧包被改动过。
        if not (bundle / FUNCTION_MANIFEST).is_file() or not (bundle / FUNCTION_HELPER).is_file():
            raise PackagingError('managed Native helper or manifest is missing')
        managed.append(str(FUNCTION_MANIFEST.relative_to('Contents')))
        verify_signature(bundle / FUNCTION_HELPER)
        manifest = json.loads((bundle / FUNCTION_MANIFEST).read_text())
        # policy 1 为当前唯一清单格式;清单 sha256 必须匹配帮助进程现状，
        # 且与构建元数据中钉入的清单一致。
        if (manifest.get('policy') != 1
                or manifest.get('relative_path') != '../Helpers/cell-function-runner'
                or manifest.get('sha256') != digest(bundle / FUNCTION_HELPER)
                or (expects_helper and build['native_function_helper'] != manifest)):
            raise PackagingError('managed Native helper differs from signed manifest')
    content_dir = bundle / CONTENT_ROOT
    if 'bundled_content' in build or content_dir.exists():
        record = build.get('bundled_content')
        content_manifest = bundle / CONTENT_MANIFEST
        if (not isinstance(record, dict)
                or set(record) != {'relative_path', 'manifest_sha256', 'file_count'}
                or record.get('relative_path') != str(CONTENT_ROOT)
                or not isinstance(record.get('manifest_sha256'), str)
                or not re.fullmatch(r'[0-9a-f]{64}', record['manifest_sha256'])
                or type(record.get('file_count')) is not int
                or record['file_count'] <= 0
                or not content_dir.is_dir() or content_dir.is_symlink()
                or not content_manifest.is_file() or content_manifest.is_symlink()):
            raise PackagingError('managed bundled content or its receipt is missing or invalid')
        actual_files = sum(1 for p in checked_tree(content_dir) if p.is_file())
        if digest(content_manifest) != record['manifest_sha256'] or actual_files != record['file_count']:
            raise PackagingError('managed bundled content differs from its signed receipt')
        managed.append(str(CONTENT_MANIFEST.relative_to('Contents')))
    # 受管资源逐个对照签名信封中的 hash2(sha256)。
    for relative in managed:
        record = envelope.get('files2', {}).get(relative, {})
        if not isinstance(record, dict) or record.get('hash2') != bytes.fromhex(digest(bundle / 'Contents' / relative)):
            raise PackagingError(f'managed resource differs from its signature: {relative}')


def validate_bundle(bundle, bundle_id, binary, source_root, verifier=verify_previous_signature):
    """确认既有 .app 是"本脚本管理的、来自同一检出的开发包"，返回其指纹。

    任何身份要素(Bundle ID、可执行名、包类型、管理者标识、元数据
    schema、二进制哈希口径、源检出路径、Cargo 产物哈希格式)不符都
    拒绝接管——避免覆盖他人、手工或其他检出构建的 App。
    verifier 为可注入点，测试用替身替换真实 codesign 验证。
    """
    checked_tree(bundle)
    try:
        info = plistlib.loads((bundle / 'Contents/Info.plist').read_bytes())
        build = json.loads((bundle / BUILD_METADATA).read_text())
    except (OSError, ValueError, plistlib.InvalidFileException) as error:
        raise PackagingError(f'{bundle} is not a managed development bundle; create a new '
                             f'--output {source_root / "target/dev-app-bundles"}: {error}') from error
    if not isinstance(info, dict) or not isinstance(build, dict):
        raise PackagingError(f'{bundle} has invalid development metadata')
    if (info.get('CFBundleIdentifier') != bundle_id
            or info.get('CFBundleExecutable') != binary
            or info.get('CFBundlePackageType') != 'APPL'
            or build.get('managed_by') != MANAGER or build.get('schema_version') != 1
            or build.get('bundle_id') != bundle_id or build.get('executable') != binary
            or build.get('binary_hash_scope') != 'cargo-artifact-before-bundle-signing'
            or build.get('source_path') != str(source_root.resolve())):
        raise PackagingError(f'{bundle} has a foreign bundle identity or source checkout')
    executable = bundle / 'Contents/MacOS' / binary
    if not executable.is_file() or not os.access(executable, os.X_OK):
        raise PackagingError(f'managed executable is missing or not executable: {executable}')
    artifact_hash = build.get('source_binary_sha256')
    if not isinstance(artifact_hash, str) or not re.fullmatch(r'[0-9a-f]{64}', artifact_hash):
        raise PackagingError(f'{bundle} has no valid Cargo artifact identity')
    verifier(bundle)
    return fingerprint(bundle)


def managed_path(relative, binary):
    """判断包内相对路径是否由本脚本管理(决定更新时如何对待该文件)。

    受管集合:Info.plist、主可执行、图标、构建元数据、帮助进程及其
    清单、内嵌作品，以及整个 _CodeSignature 目录。受管文件更新时
    重新复制;不在集合内的视为用户自有文件，硬链接保留。
    """
    return relative in {
        Path('Contents/Info.plist'), Path('Contents/MacOS') / binary,
        Path('Contents/Resources/Cell.icns'), BUILD_METADATA, FUNCTION_HELPER, FUNCTION_MANIFEST,
        EMBEDDED_PROJECT,
    } or relative.parts[:2] == ('Contents', '_CodeSignature') or relative.parts[:3] == ('Contents', 'Resources', 'cell_content')


def copy_previous_bundle(bundle, stage, binary):
    """把旧包复制进 staging:受管文件 copy2，用户自有文件硬链接。

    受管文件必须复制——签名或替换绝不能修改旧包的字节;用户自有
    文件用硬链接保留 inode 与元数据，原子交换发布后这些文件在原
    路径下依旧有效。目录元数据按逆序(先子后父)回填，保证父目录
    时间戳最后写入、不被子目录操作覆盖。
    """
    paths = checked_tree(bundle)
    directories = []
    for path in paths:
        relative = path.relative_to(bundle)
        destination = stage / relative
        if path.is_dir():
            destination.mkdir(exist_ok=True)
            directories.append((path, destination))
        elif managed_path(relative, binary):
            shutil.copy2(path, destination)
        else:
            # 保留用户文件的元数据与 inode 身份;受管文件改为复制——
            # 签名或替换绝不能改动旧包。
            os.link(path, destination)
    for source, destination in reversed(directories):
        shutil.copystat(source, destination)


# ============================================================================
# 原子发布与打包主流程
# ============================================================================

def rename_bundle(source, destination, *, swap=False):
    """一次文件系统发布:独占创建，或原子新旧交换。"""
    # 通过 ctypes 直接调用 macOS 专有 renameatx_np:
    #   RENAME_EXCL(4) —— 目标已存在则失败(不覆盖)，用于新建发布;
    #   RENAME_SWAP(2) —— 新旧原子交换，用于 --update。
    # 两种模式都保证观察者任一时刻只会看到完整旧包或完整新包。
    if sys.platform != 'darwin':
        raise PackagingError('atomic macOS bundle publication requires macOS')
    function = ctypes.CDLL(None, use_errno=True).renameatx_np
    function.argtypes = [ctypes.c_int, ctypes.c_char_p, ctypes.c_int,
                         ctypes.c_char_p, ctypes.c_uint]
    function.restype = ctypes.c_int
    # macOS SDK sys/stdio.h:RENAME_SWAP=2、RENAME_EXCL=4;sys/fcntl.h:AT_FDCWD=-2。
    if function(-2, os.fsencode(source), -2, os.fsencode(destination), 2 if swap else 4):
        error = ctypes.get_errno()
        raise OSError(error, os.strerror(error), str(destination))


def publish_bundle(bundle, *, binary_source, icon_source, info, build, update=False,
                   source_root=ROOT, signer=sign_bundle, verifier=verify_signature,
                   previous_verifier=verify_previous_signature,
                   helper_source=None, helper_sha256=None, helper_verifier=verify_signature,
                   embedded_project=None, project_validator=verify_cellapp,
                   content_source=None):
    """在 staging 中备妥全部受管文件;发布前失败则旧 App 保持原样。

    发布协议(本脚本的核心，全程"先备妥、后切换"):
      1. 取锁:以 mkdir 创建 .<包名>.package.lock 目录作为互斥锁
         (mkdir 原子，已存在即失败，天然防并发打包);
      2. --update 时先完整校验旧包(身份 + 签名 + 受管资源)并取指纹;
      3. 在同目录创建私有 staging(保证与目标同卷，renameatx_np 才能
         原子生效)，组装完整新包:复制旧包非受管内容、放入新的
         可执行/图标/帮助进程/内嵌作品、写 Info.plist 与构建元数据;
      4. 对 staging 签名并校验;
      5. 发布前再次确认旧包指纹未变(打包期间无人动过旧包);
      6. renameatx_np 原子发布——这是唯一触及目标路径的写操作;
      7. finally 清理 staging(交换成功后其中是旧包内容)与锁目录。
    signer/verifier/helper_verifier/project_validator 等均为可注入点，
    测试用替身替换 codesign 与运行时校验。
    """
    bundle = Path(bundle).absolute()
    parent = bundle.parent
    if parent.is_symlink():
        raise PackagingError('output parent must not be a symlink; use its real path')
    parent.mkdir(parents=True, exist_ok=True)
    binary = info['CFBundleExecutable']
    lock = parent / f'.{bundle.name}.package.lock'
    try:
        lock.mkdir()
    except FileExistsError as error:
        raise PackagingError(f'packaging lock already exists: {lock}') from error
    stage = None
    try:
        # 锁内留主信息(pid/目标包)，便于排查"残留锁是谁留下的"。
        (lock / 'owner.json').write_text(json.dumps({'pid': os.getpid(), 'bundle': str(bundle)}))
        old = None
        if bundle.exists() or bundle.is_symlink():
            if not update:
                raise PackagingError(f'{bundle} already exists; use --update for a managed bundle')
            old = validate_bundle(bundle, info['CFBundleIdentifier'], binary, source_root, previous_verifier)
        if embedded_project is not None:
            if binary != 'cell':
                raise PackagingError('embedded projects require the Cell executable')
            # 运行时校验前后各核对一次源快照，把"校验期间源被换"也堵死。
            require_same_cellapp(embedded_project)
            project_validator(binary_source, embedded_project.source)
            require_same_cellapp(embedded_project)
        stage = Path(tempfile.mkdtemp(prefix=f'.{bundle.name}.stage-', dir=parent))
        if old is not None:
            copy_previous_bundle(bundle, stage, binary)
        macos, resources = stage / 'Contents/MacOS', stage / 'Contents/Resources'
        macos.mkdir(parents=True, exist_ok=True)
        resources.mkdir(parents=True, exist_ok=True)
        if helper_source is not None:
            # 放入已签名帮助进程并复核:staging 内字节必须与构建 App 时
            # 钉入清单的哈希一致，清单本身也写入包内作为受管资源。
            helper = stage / FUNCTION_HELPER
            helper.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(helper_source, helper)
            helper_verifier(helper)
            if digest(helper) != helper_sha256:
                raise PackagingError('signed helper changed after App build manifest was pinned')
            manifest = {'policy': 1, 'relative_path': '../Helpers/cell-function-runner',
                        'sha256': helper_sha256}
            (stage / FUNCTION_MANIFEST).write_text(json.dumps(manifest, indent=2) + '\n')
            build = {**build, 'native_function_helper': manifest}
        shutil.copy2(binary_source, macos / binary)
        shutil.copy2(icon_source, resources / 'Cell.icns')
        project = stage / EMBEDDED_PROJECT
        if project.exists():
            # 从旧包复制来的内嵌作品一律移除:要么由下方重新复制，
            # 要么本次不再内嵌——旧字节不得原样进入新签名。
            project.unlink()
        build = {key: value for key, value in build.items() if key != 'embedded_project'}
        if embedded_project is not None:
            copy_cellapp(embedded_project, project)
            # 用"将发布的二进制"验证"将发布的作品字节"，并以回执落盘。
            project_validator(macos / binary, project)
            copied = describe_cellapp(project)
            if copied.sha256 != embedded_project.sha256 or copied.bytes != embedded_project.bytes:
                raise PackagingError('staged embedded project changed during verification')
            require_same_cellapp(embedded_project)
            build['embedded_project'] = embedded_project.receipt()
        stage_content = stage / CONTENT_ROOT
        if stage_content.exists() or stage_content.is_symlink():
            shutil.rmtree(stage_content)
        build = {key: value for key, value in build.items() if key != 'bundled_content'}
        resolved_content = Path(content_source) if content_source is not None else (Path(source_root) / 'cell_content')
        if (resolved_content / 'manifest.json').is_file():
            for src_entry in checked_tree(resolved_content):
                if src_entry.is_file():
                    with src_entry.open('rb') as handle:
                        if handle.read(44).startswith(b'version https://git-lfs.github.com/spec/v1'):
                            raise PackagingError(
                                f'bundled content contains unresolved Git LFS pointer: {src_entry}'
                            )
            shutil.copytree(resolved_content, stage_content)
            staged_files = sum(1 for p in checked_tree(stage_content) if p.is_file())
            build['bundled_content'] = {
                'relative_path': str(CONTENT_ROOT),
                'manifest_sha256': digest(stage / CONTENT_MANIFEST),
                'file_count': staged_files,
            }
        (stage / 'Contents/Info.plist').write_bytes(plistlib.dumps(info))
        # 构建元数据:身份要素 + Cargo 产物哈希(注意口径是签名前的
        # cargo 产物，binary_hash_scope 记录了这一点)+ 来源追溯信息。
        build = {**build, 'schema_version': 1, 'managed_by': MANAGER,
                 'source_path': str(source_root.resolve()),
                 'bundle_id': info['CFBundleIdentifier'], 'executable': binary,
                 'source_binary_sha256': digest(macos / binary),
                 'binary_hash_scope': 'cargo-artifact-before-bundle-signing',
                 'signing': 'ad-hoc'}
        metadata = stage / BUILD_METADATA
        metadata.write_text(json.dumps(build, indent=2, ensure_ascii=False) + '\n')
        signer(stage)
        # 更新会保留无关目录的元数据(包括旧包根目录的时间戳)。
        # 在所有嵌套写入之后刷新 staging 根的修改时间，让按包大小/
        # 时间观察的缓存能失效其聚合值。此处只改 staging;校验或
        # 发布失败时旧 App 保持不动。
        root_metadata = stage.stat()
        os.utime(stage, ns=(root_metadata.st_atime_ns, time.time_ns()))
        checked_tree(stage)
        verifier(stage)
        if old is not None:
            # 打包期间旧包必须一字未动，否则放弃发布(不覆盖陌生改动)。
            if fingerprint(bundle) != old:
                raise PackagingError('bundle changed during packaging; update was not published')
            rename_bundle(stage, bundle, swap=True)
        else:
            rename_bundle(stage, bundle)
        return bundle
    finally:
        if stage is not None and stage.exists():
            # 交换成功后这里是旧包树;无关文件仍以硬链接形式
            # 保留在新发布包内的原始路径上。
            try:
                shutil.rmtree(stage)
            except OSError as error:
                print(f'Could not remove private packaging stage {stage}: {error}', file=sys.stderr)
        try:
            shutil.rmtree(lock)
        except OSError as error:
            print(f'Could not remove packaging lock {lock}: {error}', file=sys.stderr)


def main(argv=None):
    """命令行入口:参数 → 构建 → 元数据 → 原子发布，打印最终包路径。"""
    p = parser()
    args = p.parse_args(argv)
    if sys.platform != 'darwin':
        p.error('macOS packaging must run on macOS')
    try:
        bundle_id, environment = validate_options(args)
        # 共享构建缓存目录(setdefault:已在环境中设置者优先)。
        os.environ.setdefault('CARGO_TARGET_DIR', '/Volumes/App/codex/cell/build-cache')
        # cargo metadata --locked --no-deps:只读 workspace 结构，
        # 取 target_directory 与版本号，不触发网络与构建。
        metadata_command = ['cargo', 'metadata', '--locked', '--no-deps', '--format-version', '1']
        command = ['cargo', 'build', '--locked', '-p', args.package, '--bin', APPS[args.package][1]]
        if args.requested_widget_features:
            command.extend(['--features', ','.join(args.requested_widget_features)])
        if args.offline:
            metadata_command.append('--offline')
            command.append('--offline')
        if args.release:
            command.append('--release')
        cargo_environment = build_environment(args.release)
        metadata = json.loads(subprocess.check_output(metadata_command, cwd=ROOT, env=cargo_environment))
        target = Path(metadata['target_directory'])
        name, binary = APPS[args.package]
        if args.embedded_project is not None:
            name = args.app_name
        output = args.output.expanduser() if args.output else Path('/Volumes/App/codex/cell/app-bundles')
        if output.is_symlink():
            raise PackagingError('--output must not be a symlink')
        bundle = output.resolve() / f'{name}.app'
        if bundle.exists() or bundle.is_symlink():
            if not args.update:
                raise PackagingError(f'{bundle} already exists; use --update for a managed bundle')
            # 先快速校验旧包身份——在漫长的编译之前就失败退出。
            validate_bundle(bundle, bundle_id, binary, ROOT)
        profile = 'release' if args.release else 'debug'
        # 帮助进程先于主二进制构建并签名:其哈希要钉进主 App 的构建环境。
        helper, helper_sha256 = prepare_function_helper(target, profile, offline=args.offline)
        app_environment = {**cargo_environment, 'CELL_FUNCTION_HELPER_SHA256': helper_sha256}
        subprocess.run(command, cwd=ROOT, check=True, env=app_environment)
        version = next(item['version'] for item in metadata['packages'] if item['name'] == args.package)
        # Info.plist:最小可用集 + 高分屏支持;启动项目经 LSEnvironment 传入。
        info = {'CFBundleName': name, 'CFBundleDisplayName': name,
                'CFBundleIdentifier': bundle_id, 'CFBundleExecutable': binary,
                'CFBundleIconFile': 'Cell.icns', 'CFBundlePackageType': 'APPL',
                'CFBundleVersion': version, 'CFBundleShortVersionString': version,
                'NSHighResolutionCapable': True}
        if environment:
            info['LSEnvironment'] = environment
        # 构建元数据的来源追溯部分:git HEAD、脏状态、profile、构建时间。
        build = {'source_head': subprocess.check_output(
                    ['git', '-c', 'core.fsmonitor=false', 'rev-parse', 'HEAD'], cwd=ROOT, text=True).strip(),
                 'source_dirty': bool(subprocess.check_output(
                    ['git', '-c', 'core.fsmonitor=false', 'status', '--porcelain'], cwd=ROOT)),
                 'profile': 'release' if args.release else 'debug',
                 'built_at_utc': datetime.datetime.now(datetime.timezone.utc).isoformat(),
                 'startup_environment': environment}
        if args.package == 'cell':
            # 记录真实请求，不把 Cargo 传递依赖或 Editor 固定全量配置冒充用户选择。
            build['widget_features'] = list(args.requested_widget_features)
        if args.release:
            # 记录实际生效的 profile 覆盖值，便于复现与审计。
            build['cargo_release_overrides'] = {
                key: cargo_environment[key] for key in RELEASE_PROFILE_DEFAULTS}
        bundle = publish_bundle(bundle, binary_source=target / build['profile'] / binary,
                                icon_source=ROOT / f'icons/assets/app/generated/cell-icon-app-{args.theme}.icns',
                                info=info, build=build, update=args.update,
                                helper_source=helper, helper_sha256=helper_sha256,
                                embedded_project=args.embedded_project)
        # 成功:向 stdout 打印最终包路径，供外层脚本/CI 串联使用。
        print(bundle)
        return 0
    except (PackagingError, OSError, subprocess.CalledProcessError, ValueError) as error:
        # 统一以 argparse 风格报错:信息到 stderr，退出码 2。
        p.error(str(error))


if __name__ == '__main__':
    main()
