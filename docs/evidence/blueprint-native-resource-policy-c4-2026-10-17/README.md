# Native helper 可信资源策略 C4：Main 接入与原范围证据

本版在Main C3d正式提交020c5e7f后接入三个Native生产路径：资源策略、process模块声明和专用runner启动调用。三文件逐字等原C4 r01产品源码；本轮没有新编译或重复原测试，Native2891/有效Wasm9059源码闭包证明沿已冻结结果，具体输入身份见[source-and-scope.json](source-and-scope.json)。Root最终review/commit尚待；不关闭D/E或整个M6。

## 原自动化、产品与实际运行分源

| 证据 | 已取得范围 | 不能推导为 |
| --- | --- | --- |
| 原9cd资源suite4和raw4 | 算术1+OSparent2+默认noop1；另fd/stricterfd/cpu SIGXCPU24/macOS pthread-fork | 不能相加为8测试，不能改称新Main全套重跑 |
| C4实际profiles10、SDK5、App风险19 | 原C4源真实helper/profile/SDK及scalar12+Host2+Number2+Actor3；固定88编译pin/产品身份按原receipt | 不是同Main新App全套或所有低层artifact都signed88 |
| signed88空Job controls2 | 默认及继承FD32均返回decoder70，无timeout/父kill，已reap | 不是validguest，不是失败71注入 |
| 原88 Native产品 | 新helper/Native程序签名、manifest和源闭包已核 | 不把原产物改叫新Main build |
| 两Native实际会话 | complete、每轮8完整Query、五Console samples、Stop/Save/history/cursor及受监督exit0 | 不是GUI父App RLIMIT观测或完整沙箱验证 |
| Web继承 | 与Main C3d同9059有效输入，复用同14文件fixed产品和C3d已完成的新字节first/cold收据 | 不是新C4 Trunk/Chrome运行，Native策略不在浏览器生效 |

原资源及controls摘要见[selected/controls](selected/controls/)，当前Web实际身份直接沿[C3d Main证据](../blueprint-external-animator-c3d-2026-10-17/README.md)，不重复复制Web图。

## Native 首轮与新进程冷开

| 轮次 | PID / instance | Run |
| --- | --- | --- |
| 首轮 | 10212 / 66185a76-3cd6-48eb-bbe8-b346a6e17da6 | bprun:01a147ed-e416-70d0-abe8-009f1ce02c0f |
| cold | 11425 / e903cae6-38c7-409d-ac3e-d1891aff16ab | bprun:01a147f0-bb43-7542-8049-f2262388331d |

两轮同signed88 helper及原77文件QA/副本；正常退出的监督收据、去掉项目startup变量/RUST_LOG的环境、正式空启动后明确project-open均保存。首轮独立机器empty-state为无Project/no pending；cold没有另存该机器空态，不挪用首轮state。每轮Query与各自作者基线相等，next_cursor=null；Stop同Run，finalSave为validated空Diff及各自history/cursor保持，跨session UUID不声称相等。

首轮五Print为0、0.25、0、4.049849100410938、5.599935635924339；cold为0、0.25、0、4.900449126958847、7.253761909902096。它们是Root同Run可见Console采样，不冒充机器Animator秒数API、精确2秒延迟或跨目标同时读取。每轮仅1张runtime图：首轮scope-note覆盖旧模板poses-changed措辞，不声称时序运动；StopSaved图不补作运行第二帧。

- 首轮：[机器摘要](selected/native/native-r01/compact.json)、[UI proof](selected/native/native-r01/root-ui-proof.json)、[优先scope note](selected/native/native-r01/root-ui-scope-note.json)、[运行图](selected/native/native-r01/actual-run-output.jpeg)、[StopSaved](selected/native/native-r01/stopped-saved.jpeg)。
- cold：[机器摘要](selected/native/native-cold-r01/compact.json)、[UI proof](selected/native/native-cold-r01/root-ui-proof.json)、[运行图](selected/native/native-cold-r01/actual-run-output.jpeg)、[StopSaved](selected/native/native-cold-r01/stopped-saved.jpeg)。
- [首轮launch](selected/native/empty-startup-launch-r01/launch-receipt.json) / [exit0](selected/native/empty-startup-launch-r01/process-exit.json)；[cold launch](selected/native/empty-startup-launch-cold-r01/launch-receipt.json) / [exit0](selected/native/empty-startup-launch-cold-r01/process-exit.json)。

## 资源边界

代码只在专用child main、Job/Engine/线程前安装固定策略；继承更严格soft/hard不提高，设置及回读失败在Job前退出71。原wall/fuel、kill/reap和credit规则不变。两空Job实测返回70不能写成71；Python launcher父limit前后不变不能写成实际GUI App PID的RLIMIT。

没有取得GUI父App RLIMIT、GUI/注入policy failure71、生产30秒CPU终止、硬AS/RSS、FD继承白名单/高FD清理、全部子孙/文件网络沙箱或Linux实机结论。信号恢复依赖可信Native实现，不是抵抗任意Native代码的不可捕获CPU沙箱。单独进程、正常业务成功和本页均不补足这些未测范围。

[精选文件SHA清单](selected-manifest.json)保留原件路径与字节身份；大日志、完整journal、源快照与二进制仍在原codex封存处，未为提交重复复制。
