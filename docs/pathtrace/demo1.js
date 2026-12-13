// 阶段 1–10。示意图的输入来自各章算例，读数由当前参数计算。
(() => {
  const mint = '#80dfc2', gold = '#ffbf76', coral = '#ff908a', white = '#ecf6f3';
  const muted = '#adcbc9', grid = '#396063', dark = '#10282c';
  const clamp = (x, lo = 0, hi = 1) => Math.min(hi, Math.max(lo, x));
  const pct = x => +(100 * x).toFixed(2) + '%';
  const middle = (c, x, y, text, color = white, size = 22) =>
    ink(c, x, y, text, color, size, 'center');
  const gray = x => {
    const v = Math.round(255 * clamp(x));
    return `rgb(${v},${v},${v})`;
  };
  function frame(c, x, y, w, h, color = grid, width = 2) {
    c.strokeStyle = color;
    c.lineWidth = width;
    c.strokeRect(x, y, w, h);
  }
  // 横轴和纵轴都先归一化。白点沿曲线扫过，橙点保留参数指定的读数。
  function plot(c, fn, u, labels, t) {
    const x = v => 66 + 424 * v, y = v => 280 - 207 * v;
    for (let i = 0; i <= 4; i++) {
      const v = i / 4;
      line(c, x(0), y(v), x(1), y(v), grid, 1);
      line(c, x(v), y(0), x(v), y(1), grid, 1);
      middle(c, x(v), 310, labels[i], muted, 18);
      if (!(i % 2)) ink(c, 53, y(v) + 6, String(v), muted, 18, 'right');
    }
    c.beginPath();
    for (let i = 0; i <= 320; i++) c.lineTo(x(i / 320), y(fn(i / 320)));
    c.strokeStyle = mint;
    c.lineWidth = 4;
    c.stroke();
    const sweep = (t / 5) % 1;
    dot(c, x(sweep), y(fn(sweep)), 5, white);
    line(c, x(u), y(0), x(u), y(fn(u)), gold, 2);
    line(c, x(0), y(fn(u)), x(u), y(fn(u)), gold, 2);
    dot(c, x(u), y(fn(u)), 7, gold);
  }

  demos[1] = {
    title: '同一段斜纹，需要多少个采样点？',
    hint: '两边同步移动同一张测试图。调高单批额度，观察运动网格何时停止变密。方块代表独立样本，未做插值。',
    controls: [['所选比例 s', 25, 100, 1, 100, '%'], ['单批额度 P', 32768, 524288, 32768, 262144, ' 像素']],
    draw(c, [scale, p], t) {
      const w = 1648, h = 1062, s = scale / 100;
      const cap = Math.sqrt(p / (w * h)), r = Math.min(s / 2, cap);
      const moving = [Math.floor(w * r), Math.floor(h * r)];
      const still = [Math.round(w * s), Math.round(h * s)];
      for (const [x, name, dims, color] of [[30, '运动', moving, gold], [420, '静止', still, mint]]) {
        middle(c, x + 175, 39, `${name}  ·  ${dims.join(' × ')}`, color);
        // 同一个 64 × 40 像素局部，按各自网格中心取样后放大。
        const nx = Math.round(64 * dims[0] / w), ny = Math.round(40 * dims[1] / h);
        for (let j = 0; j < ny; j++) for (let i = 0; i < nx; i++) {
          const u = (i + .5) / nx, v = (j + .5) / ny;
          const wave = Math.cos((u * 12 + Math.abs(v - .5) * 4 - t * .7) * 2 * Math.PI);
          const left = Math.round(350 * i / nx), top = Math.round(220 * j / ny);
          box(c, x + left, 63 + top, Math.round(350 * (i + 1) / nx) - left,
            Math.round(220 * (j + 1) / ny) - top, gray(.43 + .32 * wave));
        }
        middle(c, x + 175, 325, `局部约 ${nx} × ${ny} 个采样点`, muted, 20);
      }
      return `r = min(${(s / 2).toFixed(4)}, ${cap.toFixed(4)}) = ${r.toFixed(4)}。运动时共 ${moving[0] * moving[1]} 个像素，${r === s / 2 ? '宽高减半已满足额度' : '还需缩小才能放进一批'}。`;
    }
  };

  demos[2] = {
    title: '隔着阴影，邻居还能贡献多少？',
    hint: '橙点是当前反差对应的权重。把反差从 0.04 调到 0.16，再退回第一轮，比较这道限制的作用。',
    controls: [['样本数 N', 1, 128, 1, 64, ''], ['滤波轮次', 1, 4, 1, 4, ''], ['相对反差 c', 0, .4, .01, .04, '']],
    draw(c, [n, pass, contrast], t) {
      const d = 2 ** (pass - 1), limit = Math.max(.08, 1.15 / Math.sqrt(n * d));
      const weight = v => d === 1 ? 1 : Math.exp(-((v / limit) ** 4));
      const w = weight(contrast);
      ink(c, 66, 40, '新增权重', mint);
      plot(c, u => weight(.4 * u), contrast / .4, [0, .1, .2, .3, .4], t);
      middle(c, 280, 342, '相对反差 c', muted, 18);
      middle(c, 648, 86, `步长 d = ${d}`);
      middle(c, 648, 131, d === 1 ? '本轮不限制反差' : `阈值 t = ${limit.toFixed(3)}`, muted);
      middle(c, 648, 201, '保留的权重', muted, 20);
      box(c, 545, 220, 206, 16, grid);
      box(c, 545, 220, 206 * w, 16, gold);
      middle(c, 648, 282, w < .0001 ? '< 0.01%' : pct(w), gold, 28);
      const reading = w < 1e-9 ? '小于 0.000000001' : '约为 ' + (w < .0001 ? w.toFixed(9) : +w.toFixed(5));
      return `新增权重${reading}。其他条件相同时，${d === 1 ? '第一轮保留原权重' : '反差越大，跨过阴影边缘的贡献越小'}。`;
    }
  };

  demos[3] = {
    title: '把中心像素向亮处推多远？',
    hint: '四邻平均亮度固定为 0.50。把中心调到 0.65，再增加样本数，看看局部最高点会不会继续变亮。',
    controls: [['样本数 N', 1, 24, 1, 10, ''], ['中心亮度', .35, .75, .01, .6, '']],
    draw(c, [n, center], t) {
      const a = .4 * clamp((n - 4) / 12), raw = (center - .5) * a;
      const delta = clamp(raw, Math.max(-.055, Math.min(0, .4 - center)), Math.min(.055, Math.max(0, .65 - center)));
      const result = center + delta;
      for (const [dx, dy, value] of [[-1,0,.4],[0,-1,.45],[0,1,.5],[1,0,.65],[0,0,center]]) {
        const x = 185 + dx * 93, y = 178 + dy * 93;
        box(c, x - 44, y - 44, 88, 88, gray(value));
        if (!dx && !dy) frame(c, x - 44, y - 44, 88, 88, gold, 4);
        middle(c, x, y + 7, value.toFixed(2), value < .48 ? white : '#071818');
      }
      const x = v => 406 + (v - .25) * 600;
      middle(c, 581, 61, `强度 a = ${a.toFixed(3)}`, mint);
      for (const [i, label, value, color] of [[0,'原值',center,gold],[1,'直接增强',center + raw,coral],[2,'限幅后',result,mint]]) {
        const y = 133 + 78 * i;
        ink(c, 405, y - 16, label, color);
        ink(c, 765, y - 16, value.toFixed(3), color, 21, 'right');
        line(c, 406, y, 766, y, grid, 6);
        line(c, x(Math.min(.4, center)), y, x(Math.max(.65, center)), y, muted, 6);
        dot(c, x(value), y, 8, color);
      }
      const f = (t / 3) % 1;
      dot(c, x(center + raw * clamp(f * 2) + (delta - raw) * clamp(f * 2 - 1)), 133 + 156 * f, 5, white);
      middle(c, 580, 335, '浅色线段为邻域亮度范围', muted, 18);
      return `四邻平均为 0.50。计算增量 ${raw.toFixed(4)}，限幅后为 ${delta.toFixed(4)}，中心亮度变为 ${result.toFixed(4)}。`;
    }
  };

  demos[4] = {
    title: '从中性灰到高光，曲线怎样压缩亮度？',
    hint: '沿曲线看白点怎样爬升。橙点对应所选灰度与曝光。下方数字是线性亮度，色块另做 sRGB 编码。',
    controls: [['场景灰度', 0, 1, .01, .18, ''], ['曝光', -2, 2, .1, 0, ' EV']],
    draw(c, [v, ev], t) {
      const input = v * 2 ** ev, x = input / .6;
      const num = x => x * (x + .0245786) - .000090537;
      const den = x => x * (.983729 * x + .432951) + .238081;
      const fit = x => clamp(num(x) / den(x));
      const out = fit(x);
      ink(c, 66, 40, '拟合输出', mint);
      plot(c, u => fit(4 * u / .6), input / 4, [0, 1, 2, 3, 4], t);
      middle(c, 280, 342, '曝光后的线性灰度', muted, 18);
      middle(c, 647, 69, `x = ${x.toFixed(3)}`, gold);
      middle(c, 647, 122, num(x).toFixed(5));
      line(c, 570, 134, 724, 134, muted, 2);
      middle(c, 647, 162, den(x).toFixed(5));
      const srgb = out <= .0031308 ? out * 12.92 : 1.055 * out ** (1 / 2.4) - .055;
      box(c, 552, 190, 190, 81, gray(srgb));
      middle(c, 647, 309, `输出 ≈ ${out.toFixed(4)}`, gold);
      return `曝光后的灰度为 ${input.toFixed(4)}，除以 0.6 再代入分式，限制到 [0, 1] 后约为 ${out.toFixed(4)}。输入越亮，高光区的斜率越小。`;
    }
  };

  demos[5] = {
    title: '拉伸斜面，哪根箭头还贴着它？',
    hint: '白点沿拉伸后的表面滑动。把横向倍率调回 1，两种切线会重合。留意绿色切线与蓝色法线之间的直角。',
    controls: [['横向倍率', 1, 5, .1, 3, ' 倍'], ['原始倾角', 10, 80, 1, 45, '°']],
    draw(c, [scale, angle], t) {
      const slope = Math.tan(angle * Math.PI / 180);
      const good = Math.atan(slope / scale), bad = Math.atan(slope * scale);
      const degrees = a => (a * 180 / Math.PI).toFixed(1) + '°';
      const point = (a, r) => [224 + r * Math.cos(a), 193 - r * Math.sin(a)];
      function arrow(a, r, color) {
        const [x, y] = point(a, r);
        line(c, 224, 193, x, y, color, 4);
        for (const b of [a - .45, a + .45])
          line(c, x, y, x - 16 * Math.cos(b), y + 16 * Math.sin(b), color, 4);
      }
      line(c, 44, 193, 410, 193, grid, 2);
      line(c, 224, 34, 224, 346, grid, 2);
      line(c, ...point(good, -150), ...point(good, 156), '#396c6c', 16);
      arrow(bad, 158, coral);
      arrow(good, 139, mint);
      arrow(good + Math.PI / 2, 136, '#87caff');
      const a = point(good, 24), b = point(good + Math.PI / 2, 24);
      const corner = [a[0] + b[0] - 224, a[1] + b[1] - 193];
      line(c, ...a, ...corner, white, 2);
      line(c, ...b, ...corner, white, 2);
      dot(c, ...point(good, 126 * Math.sin(t * 1.5)), 7, white);
      ink(c, 441, 72, `表面切线 AT    ${degrees(good)}`, mint, 23);
      ink(c, 441, 128, `误用 A⁻ᵀT       ${degrees(bad)}`, coral, 23);
      ink(c, 441, 184, `法线 A⁻ᵀN       ${degrees(good + Math.PI / 2)}`, '#87caff', 23);
      ink(c, 441, 270, '变换后的切线与法线', muted);
      ink(c, 441, 310, '(AT) · (A⁻ᵀN) = 0', white, 26);
      return `切线斜率从 ${slope.toFixed(3)} 变为 ${(slope / scale).toFixed(3)}。误用逆转置会偏转 ${degrees(bad - good)}。`;
    }
  };

  demos[6] = {
    title: '只差一个像素，能不能留在本层？',
    hint: '逐个试探起点时，能放下就画橙框，触顶失败就画红框。绿框标出最终位置。把高度从 2048 加到 2049，看看结果。',
    controls: [['贴图宽度', 512, 4096, 512, 2048, ' px'], ['贴图高度', 512, 4096, 1, 2048, ' px']],
    draw(c, [w, h], t) {
      const tops = [2816, 1024, 2048, 3072], k = 240 / 4096;
      const candidates = [];
      for (let i = 0; i * 1024 + w <= 4096; i++) {
        const y = Math.max(...tops.slice(i, i + Math.ceil(w / 1024)));
        candidates.push({x: i * 1024, y, fits: y <= 4096 - h});
      }
      const best = candidates.filter(p => p.fits).sort((a, b) => a.y - b.y || a.x - b.x)[0];
      const probe = candidates[Math.floor(t / 1.2) % candidates.length];
      for (const x of [58, 503]) {
        middle(c, x + 120, 35, x === 58 ? '当前层' : '下一层');
        frame(c, x, 55, 240, 240, muted);
      }
      tops.forEach((top, i) => {
        box(c, 58 + i * 60, 295 - top * k, 59, top * k, grid);
        middle(c, 88 + i * 60, 283, String(top), white, 17);
      });
      const bx = best ? 58 + k * best.x : 503, by = 295 - k * (h + (best?.y || 0));
      box(c, bx, by, w * k, h * k, '#27544d');
      frame(c, bx, by, w * k, h * k, mint, 4);
      const top = 295 - k * probe.y, height = Math.min(h * k, top - 55);
      frame(c, 58 + probe.x * k + 3, top - height + 3, w * k - 6, height - 6, probe.fits ? gold : coral, 3);
      middle(c, 400, 94, `x = ${probe.x}`, gold);
      middle(c, 400, 137, `y = ${probe.y}`);
      middle(c, 400, 180, `H − h = ${4096 - h}`, muted, 19);
      middle(c, 400, 244, probe.fits ? '能放下' : '超出页顶', probe.fits ? gold : coral);
      middle(c, 400, 335, best ? `最低可用底边 y = ${best.y}，起点 x = ${best.x}` : '当前层没有足够空间，转入空白层', mint);
      return `允许的最高底边是 4096 − ${h} = ${4096 - h}。${best ? `所选位置距页顶还剩 ${4096 - h - best.y} 像素。` : '所有足够宽的位置都超高，贴图按原尺寸放入下一层。'}`;
    }
  };

  demos[7] = {
    title: '两次透明判断，为何不能只平移一次？',
    hint: '横、纵坐标分别是两次抽样值。只有落进右上绿色区域才穿过两层。把平移量归零，看看复用同一个数的结果。',
    controls: [['每层不透明度', 10, 90, 1, 50, '%'], ['固定平移量', 0, 1, .000001, .618034, '']],
    draw(c, [opacity, shift], t) {
      const a = opacity / 100, p = 1 - a;
      // 平移在 1 处折返；分别计算不折返、折返时的重合长度。
      const joint = Math.max(0, p - shift) + Math.max(0, p + shift - 1);
      const count = 1 + Math.floor(t * 70) % 384;
      for (const [x, title, rate, shifted] of [[81,'固定平移',joint,true],[477,'独立抽样',p * p,false]]) {
        middle(c, x + 120, 36, title);
        box(c, x + 240 * a, 54, 240 * p, 240 * p, '#24594f');
        frame(c, x, 54, 240, 240, muted);
        line(c, x + 240 * a, 54, x + 240 * a, 294, mint, 1);
        line(c, x, 54 + p * 240, x + 240, 54 + p * 240, mint, 1);
        // 每帧从相同种子重放，左右共用第一维样本。
        let seed = 83;
        const random = () => ((seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) / 4294967296);
        for (let i = 0; i < 384; i++) {
          const u = random(), other = random(), v = shifted ? (u + shift) % 1 : other;
          const color = u >= a && v >= a ? mint : gold;
          dot(c, x + 240 * u, 294 - 240 * v, i === count ? 5 : 2.4, i <= count ? color : color + '44');
        }
        middle(c, x + 120, 333, `理论透过率 ${pct(rate)}`, mint);
      }
      return `单层透过率 ${pct(p)}，独立时为 ${pct(p)} × ${pct(p)} = ${pct(p * p)}。固定平移后，两段通过区间的重合长度为 ${joint.toFixed(6)}。`;
    }
  };

  demos[8] = {
    title: '四次选灯，哪些组合被漏掉了？',
    hint: '两盏灯等概率选取，透过率均为 50%。跟着橙框逐次看贡献，再把 A 和 B 调到相同亮度，比较两列均值。',
    controls: [['灯 A 贡献', 0, 8, .5, 4, ''], ['灯 B 贡献', 0, 8, .5, 1, '']],
    draw(c, [a, b], t) {
      const active = Math.floor(t / 1.1) % 4;
      for (const [x, title, pass] of [[35,'只试两种组合',[0,0,1,1]],[425,'四种组合各一次',[0,1,0,1]]]) {
        middle(c, x + 170, 41, title);
        let sum = 0;
        pass.forEach((ok, i) => {
          const value = ok * (i < 2 ? a : b) * 2, y = 63 + i * 53;
          sum += value;
          if (i === active) frame(c, x, y, 340, 49, gold, 2);
          ink(c, x + 12, y + 33, `${i + 1}   ${i < 2 ? 'A' : 'B'}  ${ok ? '通过' : '遮挡'}`, ok ? mint : muted, 20);
          box(c, x + 145, y + 16, 125, 16, grid);
          box(c, x + 145, y + 16, value / 16 * 125, 16, mint);
          ink(c, x + 320, y + 33, value, white, 21, 'right');
        });
        middle(c, x + 170, 324, `均值  ${sum} ÷ 4 = ${sum / 4}`, mint);
      }
      return `每次通过时，贡献要除以选灯概率 0.5。目标为 (${a} + ${b}) × 0.5 = ${(a + b) / 2}。左侧只收到 B 的光，均值为 ${b}。`;
    }
  };

  demos[9] = {
    title: '两端都亮，才像一条连续的线',
    hint: '橙框依次检查四个方向。拉低右上角的亮度，看方向得分怎样变化。再调节另一处孤立亮点，比较两种回混结果。',
    controls: [['右上角亮度', .3, 1.3, .01, 1.01, ''], ['孤立亮点', .5, 2, .01, 1.5, '']],
    draw(c, [end, raw], t) {
      const values = [.3,.35,end,.43,.96,.49,.93,.38,.34];
      const axes = [[3,5],[1,7],[0,8],[2,6]], index = Math.floor(t) % 4;
      const diffs = axes.map(pair => Math.max(...pair.map(i => Math.abs(values[i] - .96))));
      const closest = Math.min(...diffs) / (.96 + .04);
      const u = clamp((closest - .08) / .12), score = 1 - u * u * (3 - 2 * u);
      middle(c, 187, 36, '第一轮 · 方向检查');
      values.forEach((v, i) => {
        const x = 67 + i % 3 * 81, y = 53 + Math.floor(i / 3) * 81;
        box(c, x, y, 76, 76, gray(v / 1.3));
        middle(c, x + 38, y + 45, v.toFixed(2), v > .67 ? dark : white, 20);
        if (i === 4 || axes[index].includes(i)) frame(c, x, y, 76, 76, gold, 4);
      });
      middle(c, 187, 332, `本方向最大偏差 ${diffs[index].toFixed(2)}`, gold, 20);
      ink(c, 369, 65, `最小相对偏差  ${closest.toFixed(2)}`);
      ink(c, 369, 111, `方向得分  ${score.toFixed(3)}`, mint, 25);
      line(c, 369, 145, 746, 145, grid, 2);
      ink(c, 369, 187, '最后一轮 · 另一处孤立亮点');
      const direct = .46 + .08 * raw, bounded = .46 + .08 * Math.min(raw, .52);
      for (const [y, name, value, color] of [[238,'直接回混',direct,coral],[301,'先限幅',bounded,mint]]) {
        ink(c, 369, y, name, color);
        ink(c, 745, y, value.toFixed(4), color, 21, 'right');
        box(c, 369, y + 10, 376, 10, grid);
        box(c, 369, y + 10, 376 * (value - .5) / .12, 10, color);
      }
      return `四个方向中最小的相对偏差为 ${closest.toFixed(2)}，得分为 ${score.toFixed(3)}。右下横条表示相对 0.50 的增量。把亮点限制到 [0.48, 0.52] 再混回 8%，输出为 ${bounded.toFixed(4)}。`;
    }
  };

  // 取 Sobol 前两维的前四个方向数，将每个坐标移到 1/16 区间中心。
  const samples = Array.from({length: 16}, (_, i) => {
    let u = 0, v = 0;
    for (let bit = 0; bit < 4; bit++) if (i & (1 << bit)) {
      u ^= 8 >> bit;
      v ^= [8, 12, 10, 15][bit];
    }
    return [(u + .5) / 16, (v + .5) / 16];
  });
  demos[10] = {
    title: '16 个落点，能不能覆盖 16 个子格？',
    hint: '白圈标记同一条射线，橙点表示命中右上角。把水平平移归零，再把遮挡边长调到 0.30，看看子格内的误差。',
    controls: [['水平平移', 0, 1, .01, .08, ''], ['遮挡边长', .05, .95, .01, .25, '']],
    draw(c, [shift, size], t) {
      const counts = [];
      for (const [x, title, offset] of [[78,'保留分层',0],[480,'额外平移',shift]]) {
        const cells = new Set();
        let hits = 0;
        box(c, x + 240 * (1 - size), 54, 240 * size, 240 * size, '#794f30');
        for (let i = 0; i <= 4; i++) {
          line(c, x + 60 * i, 54, x + 60 * i, 294, muted, 1);
          line(c, x, 54 + 60 * i, x + 240, 54 + 60 * i, muted, 1);
        }
        samples.forEach(([base, v], i) => {
          const u = (base + offset) % 1, hit = u >= 1 - size && v >= 1 - size;
          cells.add(Math.floor(4 * u) + 4 * Math.floor(4 * v));
          if (hit) hits++;
          const px = x + 240 * u, py = 294 - 240 * v;
          if (i === Math.floor(t * 3) % 16) {
            dot(c, px, py, 10, white);
            dot(c, px, py, 8, dark);
          }
          dot(c, px, py, 5, hit ? gold : mint);
        });
        counts.push(hits);
        middle(c, x + 120, 36, `${title} · 走遍 ${cells.size} 格`);
        middle(c, x + 120, 334, `命中 ${hits} / 16  =  ${pct(hits / 16)}`, gold);
      }
      return `真实面积占比为 ${size}² = ${pct(size * size)}。Box 估计分别为 ${pct(counts[0] / 16)} 和 ${pct(counts[1] / 16)}。边界切过子格时，即使每格都有样本也可能出现误差。`;
    }
  };
})();
