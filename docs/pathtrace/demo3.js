// 第 21–30 章。时间只驱动演示过程，数值取自当前参数。
(() => {
  const mint = '#80dfc2', gold = '#ffbf76', red = '#ff9087', blue = '#93c6ff';
  const pale = '#ecf6f3', muted = '#a8c7c6', grid = '#305256', dark = '#10282c';
  const rad = Math.PI / 180;
  const count = n => n.toLocaleString('en-US');
  const center = (c, x, y, s, color = pale, size = 21) => ink(c, x, y, s, color, size, 'center');
  function arrow(c, x, y, dx, dy, color, phase) {
    const a = Math.atan2(dy, dx);
    line(c, x, y, x + dx, y + dy, color);
    for (const b of [a - 0.48, a + 0.48]) {
      line(c, x + dx, y + dy, x + dx - 12 * Math.cos(b), y + dy - 12 * Math.sin(b), color);
    }
    if (phase !== undefined) dot(c, x + phase * dx, y + phase * dy, 5, color);
  }

  demos[21] = {
    title: '反射线何时穿过表面？',
    hint: '蓝色箭头从表面指向左上方的观察者，法线向右倾。把倾角从 0° 慢慢调大，观察原反射线与校正线何时分开。',
    controls: [['视线离地角', 0.5, 90, 0.5, 15, '°'], ['法线倾角 θ', 0, 45, 0.5, 20, '°']],
    draw(c, [view, tilt], t) {
      const v = view * rad, z = Math.sin(v), x = -Math.cos(v), limit = Math.min(0.9 * z, 0.01);
      const raw = tilt * rad, h = Math.sin(v - 2 * raw);
      const root = Math.sqrt(x * x + (z - limit) * (z + limit));
      const corrected = h >= limit ? raw : Math.atan2(z - limit, root - x);
      const ray = (a, len, color, phase) =>
        arrow(c, 221, 187, len * Math.cos(a), -len * Math.sin(a), color, phase);
      box(c, 18, 187, 406, 151, '#213c3e');
      line(c, 18, 187, 424, 187, muted, 2);
      line(c, 221, 38, 221, 187, muted, 2);
      ray(Math.PI - v, 156, blue);
      ray(Math.PI / 2 - raw, 123, gold);
      ray(v - 2 * raw, 140, red, t / 2 % 1);
      ray(Math.PI / 2 - corrected, 108, mint);
      ray(v - 2 * corrected, 171, mint, t / 2 % 1);
      dot(c, 221, 187, 5, pale);
      ink(c, 35, 311, '表面下方', muted);
      ink(c, 455, 47, '视线向上分量  z = ' + z.toFixed(4), blue);
      ink(c, 455, 97, '原法线倾角  ' + tilt + '°', gold);
      ink(c, 455, 140, '原反射高度  h = ' + h.toFixed(4), red);
      line(c, 455, 174, 760, 174, grid, 2);
      ink(c, 455, 212, '最低高度  L = ' + limit.toFixed(4), muted);
      ink(c, 455, 263, '校正后倾角  ' + (corrected / rad).toFixed(2) + '°', mint);
      ink(c, 455, 309, '反射高度  ' + Math.sin(v - 2 * corrected).toFixed(4), mint);
      return h >= limit ? 'h ≥ L，保留原法线。两条反射线重合。' :
        'h < L，沿原倾斜平面向竖直方向转回 ' + ((raw - corrected) / rad).toFixed(2) + '°，使反射高度恰好达到下限。';
    }
  };

  demos[22] = {
    title: '同一格天空，摊平和卷起',
    hint: '天空亮度均匀。把选中行从北极移到赤道，比较抽中概率。两边的光点对应同一个方向，按球面面积从上向下扫过。',
    controls: [['选中行（从北向南）', 1, 4, 1, 1, ''], ['经度列数 W', 4, 12, 1, 4, '']],
    draw(c, [row, w], t) {
      const a = Math.PI / w, j = Math.floor(w / 2);
      const top = Math.cos((row - 1) * Math.PI / 4), bottom = Math.cos(row * Math.PI / 4);
      const omega = 2 * a * (top - bottom), cell = 320 / w;
      center(c, 200, 34, '经纬图  ' + w + ' × 4');
      center(c, 589, 34, '单位球 · 正投影');
      box(c, 40 + cell * j, 77 + (row - 1) * 48, cell, 48, '#8c6845');
      for (let i = 0; i <= w; i++) line(c, 40 + i * cell, 77, 40 + i * cell, 269, muted, 1);
      for (let i = 0; i <= 4; i++) line(c, 40, 77 + 48 * i, 360, 77 + 48 * i, muted, 1);
      const r = 119;
      dot(c, 589, 173, r, '#1d4548');
      // 球面正投影中，纬圈的可见半径是 r·sin θ。
      for (let i = 0; i <= 4; i++) {
        const y = Math.cos(i * Math.PI / 4), dx = r * Math.sin(i * Math.PI / 4);
        line(c, 589 - dx, 173 - y * r, 589 + dx, 173 - y * r, muted, 1);
      }
      for (let i = -w; i <= w; i++) {
        const phi = (2 * i + 1) * a;
        if (Math.abs(phi) > Math.PI / 2) continue;
        c.beginPath();
        for (let k = 0; k <= 80; k++) {
          const theta = k * Math.PI / 80;
          c.lineTo(589 + r * Math.sin(phi) * Math.sin(theta), 173 - r * Math.cos(theta));
        }
        c.strokeStyle = muted;
        c.lineWidth = 1;
        c.stroke();
      }
      c.beginPath();
      for (const sign of [1, -1]) {
        for (let k = 0; k <= 48; k++) {
          const theta = (row - 1 + (sign > 0 ? k : 48 - k) / 48) * Math.PI / 4;
          c.lineTo(589 + sign * r * Math.sin(a) * Math.sin(theta), 173 - r * Math.cos(theta));
        }
      }
      c.fillStyle = '#8c6845';
      c.fill();
      const y = top - (top - bottom) * (t / 4 % 1), u = 0.5 + 0.43 * Math.sin(4 * t);
      dot(c, 40 + (j + u) * cell, 77 + 192 * Math.acos(y) / Math.PI, 6, gold);
      dot(c, 589 + r * Math.sqrt(1 - y * y) * Math.sin((2 * u - 1) * a), 173 - r * y, 6, gold);
      center(c, 200, 325, '抽中概率  ' + (100 * omega / (4 * Math.PI)).toFixed(2) + '%', gold);
      center(c, 589, 325, 'Ω = ' + omega.toFixed(3) + ' 球面度', gold);
      return '该格面积是同列第一格的 ' + ((top - bottom) / (1 - Math.SQRT1_2)).toFixed(2) +
        ' 倍。概率除以面积，方向密度始终是 1/(4π) ≈ 0.0796。';
    }
  };

  demos[23] = {
    title: '沿一条下降路径数写栈次数',
    hint: '绿线是直接走的路，橙色分支暂存到栈里。到达叶子后，观察后存入的分支如何先取出。这里只统计下降时的写入。',
    controls: [['单命中 S', 0, 16, 1, 6, '层'], ['双命中 D', 0, 16, 1, 3, '层']],
    draw(c, [s, d], t) {
      const n = s + d, dx = 700 / Math.max(1, n);
      const step = (t * 3) % (n + d + 3), depth = Math.min(n, Math.floor(step) + 1);
      const seen = n ? Math.floor(depth * d / n) : 0;
      const held = Math.max(0, seen - Math.floor(Math.max(0, step - n - 0.5)));
      ink(c, 42, 34, step < n ? '向下查找' : held ? '回查暂存分支' : '栈已清空', mint);
      ink(c, 758, 34, '栈内 ' + held + ' / 32', gold, 21, 'right');
      for (let i = 0; i < n; i++) {
        const x = 50 + i * dx, k = Math.floor((i + 1) * d / n);
        line(c, x, 94, x + dx, 94, i < depth ? mint : grid);
        if (k > Math.floor(i * d / n)) {
          const color = k <= held ? gold : k <= seen ? muted : grid;
          line(c, x, 94, x + 12, 157, color, 2);
          dot(c, x + 12, 157, 8, color);
        }
        dot(c, x, 94, 7, i < depth ? mint : grid);
      }
      dot(c, 50 + n * dx, 94, 7, depth === n ? mint : grid);
      dot(c, 50 + Math.min(step, n) * dx, 94, 5, pale);
      for (let i = 0; i < 32; i++) box(c, 50 + 22 * i, 190, 18, 19, i < held ? gold : grid);
      const bar = (y, label, writes, total, color) => {
        ink(c, 43, y, label);
        box(c, 153, y - 16, 464, 19, grid);
        box(c, 153, y - 16, 464 * writes / Math.max(1, s + 2 * d), 19, color);
        ink(c, 758, y, writes + ' / ' + total + ' 次', color, 20, 'right');
      };
      bar(264, '原写入', depth + seen, s + 2 * d, blue);
      bar(319, '新写入', seen, d, mint);
      return '原来 S + 2D = ' + (s + 2 * d) + ' 次，现在只写 D = ' + d + ' 次，少写 ' + n + ' 次。路径深度为 ' + n + '，最多同时占用 ' + d + ' 个槽位。';
    }
  };

  demos[24] = {
    title: '最后一块的图层从哪里开始？',
    hint: '上排按块容量显示填充量，下排把当前块的有效数据铺满。开关引导图和接影层，比较同一张 960 × 600 快照的布局。',
    controls: [['两张引导图', 0, 1, 1, 1, ''], ['接影层', 0, 1, 1, 0, '']],
    draw(c, [guides, shadow], t) {
      const planes = [['RGBA', 16, mint], ['SPP', 4, gold]];
      if (guides) planes.push(['反照率', 12, blue], ['法线', 12, '#c0aaf1']);
      if (shadow) planes.push(['接影', 12, red]);
      const bytes = 20 + guides * 24 + shadow * 12, cap = Math.floor(8388608 / bytes);
      const total = 960 * 600, chunks = Math.ceil(total / cap), w = 720 / chunks;
      const pos = t / 2 % chunks, active = Math.floor(pos);
      const n = Math.min(cap, total - active * cap);
      ink(c, 40, 36, '8 MiB 每块  ·  最多 ' + count(cap) + ' 像素');
      ink(c, 760, 36, bytes + ' 字节 / 像素', gold, 21, 'right');
      for (let i = 0; i < chunks; i++) {
        const x = 40 + i * w, used = Math.min(1, total / cap - i);
        box(c, x, 65, w - 10, 32, grid);
        box(c, x, 65, (w - 10) * used, 32, active === i ? gold : mint);
        center(c, x + (w - 10) / 2, 129, '第 ' + (i + 1) + ' 块', active === i ? gold : muted);
      }
      ink(c, 40, 184, '第 ' + (active + 1) + ' 块  ·  ' + count(n) + ' 像素');
      ink(c, 760, 184, count(n * bytes) + ' 字节', gold, 21, 'right');
      const scan = (pos - active) * bytes;
      let offset = 0;
      for (const [name, b, color] of planes) {
        const x = 40 + 720 * offset / bytes, width = 720 * b / bytes;
        box(c, x, 211, width - 2, 56, color);
        center(c, x + width / 2, 246, name, dark, 18);
        if (scan >= offset && scan < offset + b) {
          ink(c, 40, 324, name + ' 的起点  =  ' + offset + ' × ' + count(n) + '  =  ' + count(offset * n) + ' 字节', color);
        }
        offset += b;
      }
      const x = 40 + 720 * scan / bytes;
      line(c, x, 200, x, 219, pale, 3);
      line(c, x, 259, x, 278, pale, 3);
      return '共 ' + chunks + ' 块，末块有 ' + count(total - (chunks - 1) * cap) + ' 像素。每层起点都按当前块的实际像素数计算。';
    }
  };

  demos[25] = {
    title: '像素额度怎样限制预览面积？',
    hint: '白框是固定视口，彩色矩形按相同比例标出采样图的实际尺寸。拖动结束 180 毫秒后恢复清晰。把比例调低，找出面积上限不再生效的时刻。',
    controls: [['所选比例 s', 25, 100, 5, 100, '%'], ['运动额度 P', 16384, 131072, 16384, 131072, ' 像素']],
    draw(c, [percent, p], t) {
      const w = 1648, h = 1062, s = percent / 100, cap = Math.sqrt(p / (w * h));
      const f = Math.min(s / 2, cap), mw = Math.floor(w * f), mh = Math.floor(h * f);
      const phase = t % 5, moving = phase < 3.18;
      const width = moving ? mw : Math.round(w * s), height = moving ? mh : Math.round(h * s);
      const color = moving ? gold : mint;
      ink(c, 32, 36, '视口  1648 × 1062');
      ink(c, 416, 36, phase < 3 ? '拖动中' : moving ? '等待恢复' : '静止', color, 21, 'right');
      box(c, 32, 65, 384, 384 * h / w, '#1a393d');
      const frame = (a, b, col, filled) => {
        const dx = 192 * a / w, dy = 192 * b / w;
        if (filled) box(c, 224 - dx, 189 - dy, 2 * dx, 2 * dy, col);
        else {
          c.strokeStyle = col;
          c.lineWidth = 2;
          c.strokeRect(224 - dx, 189 - dy, 2 * dx, 2 * dy);
        }
      };
      frame(width, height, color, true);
      // 网格随视角旋转，松手时先冻结，等 180 ms 后才切回完整尺寸。
      const radius = 94 * height / h, spin = Math.min(phase, 3) * Math.PI * 2 / 3;
      dot(c, 224, 189, radius, dark);
      for (let i = 0; i < 8; i++) {
        const phi = spin + i * Math.PI / 4;
        if (Math.cos(phi) < 0) continue;
        c.beginPath();
        for (let k = 0; k <= 40; k++) {
          const theta = Math.PI * k / 40;
          c.lineTo(224 + radius * Math.sin(theta) * Math.sin(phi), 189 - radius * Math.cos(theta));
        }
        c.strokeStyle = color;
        c.lineWidth = 1.5;
        c.stroke();
      }
      line(c, 224 - radius, 189, 224 + radius, 189, color, 1.5);
      frame(w, h, pale);
      if (moving) frame(w * s / 2, h * s / 2, blue);
      ink(c, 454, 57, '运动时的两个上限', muted);
      ink(c, 454, 102, '比例减半  ' + (s / 2).toFixed(5), blue);
      ink(c, 454, 143, '面积开方  ' + cap.toFixed(5), gold);
      ink(c, 454, 185, '取较小值  f = ' + f.toFixed(5));
      line(c, 454, 212, 761, 212, grid, 2);
      ink(c, 454, 257, '当前  ' + width + ' × ' + height, color, 24);
      ink(c, 454, 301, count(width * height) + ' 像素', color);
      for (const [start, end, col] of [[0, 3, gold], [3, 3.18, blue], [3.18, 5, mint]]) {
        line(c, 32 + start * 76.8, 336, 32 + end * 76.8, 336, col, 4);
      }
      dot(c, 32 + phase * 76.8, 336, 6, pale);
      return '运动时由' + (cap < s / 2 ? '面积额度' : '所选比例的一半') + '限制。宽高分别向下取整，得到 ' +
        mw + ' × ' + mh + ' = ' + count(mw * mh) + ' 像素，未超过 ' + count(p) + '。';
    }
  };

  demos[26] = {
    title: '一票反对会改变多少次采样？',
    hint: '左图是 8 × 8 个像素的投票，右图每格代表一轮。假设第 32 轮后背景不再变化。把不稳定像素从 0 调到 1，比较两种采样节奏。',
    controls: [['总轮数 R', 32, 96, 1, 64, '轮'], ['投票时不稳定的像素', 0, 64, 1, 0, '个']],
    draw(c, [r, unstable], t) {
      const sample = i => unstable > 0 || i <= 32 || i % 8 === 0;
      const round = Math.min(r, 1 + Math.floor(t * 12) % (r + 16));
      const total = unstable ? r : 32 + Math.floor((r - 32) / 8);
      center(c, 162, 40, '第 32 轮前的记录');
      center(c, 544, 40, '第 ' + round + ' / ' + r + ' 轮');
      for (let i = 0; i < 64; i++) {
        box(c, 54 + i % 8 * 27, 70 + Math.floor(i / 8) * 27, 23, 23, i < unstable ? red : mint);
      }
      let samples = 0;
      for (let i = 1; i <= r; i++) {
        const x = 343 + (i - 1) % 16 * 26, y = 76 + Math.floor((i - 1) / 16) * 36;
        if (i <= round && sample(i)) samples++;
        const color = !sample(i) ? grid : i <= 32 ? blue : gold;
        box(c, x, y, 20, 25, i <= round ? color : color + '50');
        if (i === round) {
          c.strokeStyle = pale;
          c.lineWidth = 2;
          c.strokeRect(x - 2, y - 2, 24, 29);
        }
      }
      center(c, 162, 327, unstable ? '全组每轮都采' : '全组通过投票', unstable ? red : mint);
      center(c, 544, 327, (sample(round) ? '采样' : '跳过') + '  ·  每像素已采 ' + samples + ' 次', pale);
      return '每像素最终采 ' + total + ' 次，跳过 ' + (r - total) + ' 轮。' +
        (unstable ? '组内有反对票，保留全部轮次。' : '第 32 轮后，每满 8 轮复查一次，跳过时样本序号不变。');
    }
  };

  demos[27] = {
    title: '法线的 Y 方向如何影响平均绝对差？',
    hint: '在两块相同的浮雕上移动光源。只改变右侧法线的 Y 系数，比较两图与逐通道绝对差。这里用合成纹理演示 MAE，数值不代表实测岩石。',
    controls: [['对照图 Y 系数', -1, 1, 0.1, -1, ''], ['光线离地角', 5, 90, 5, 35, '°']],
    draw(c, [scale, angle], t) {
      const azimuth = t * 0.9 + Math.PI / 4, horizontal = Math.cos(angle * rad);
      const lx = horizontal * Math.cos(azimuth), ly = horizontal * Math.sin(azimuth), lz = Math.sin(angle * rad);
      const n = 32, channels = 3 * n * n;
      let sum = 0;
      center(c, 140, 42, '参考图  Y × 1', mint);
      center(c, 400, 42, '对照图  Y × ' + scale, blue);
      center(c, 660, 42, '绝对差', gold);
      const rgb = (x, y) => {
        const light = (x * lx + y * ly + lz) / Math.sqrt(1 + x * x + y * y);
        const value = 0.13 + 0.87 * Math.max(0, light);
        return [248, 188, 120].map(v => Math.round(value * v));
      };
      for (let i = 0; i < n; i++) for (let j = 0; j < n; j++) {
        const u = (i + 0.5) * 4 * Math.PI / n, v = (j + 0.5) * 4 * Math.PI / n;
        const x = Math.sin(u) * Math.cos(v), y = Math.cos(u) * Math.sin(v);
        const a = rgb(x, y), b = rgb(x, y * scale), diff = a.map((v, k) => Math.abs(v - b[k]));
        sum += diff[0] + diff[1] + diff[2];
        [a, b, diff].forEach((pixel, index) => {
          c.fillStyle = 'rgb(' + pixel.join(',') + ')';
          c.fillRect(28 + 260 * index + i * 7, 68 + j * 7, 7, 7);
        });
      }
      center(c, 400, 332, 'Σ |差值| = ' + count(sum) + '     ·     MAE = ' + (sum / channels).toFixed(2), gold, 23);
      return '两图各有 32 × 32 个像素，绝对差之和要除以 ' + count(channels) +
        '。' + (scale === 1 ? '法线一致，光源移到哪里，差值都是零。' : '试把 Y 系数设为 1，让两张图逐像素重合。');
    }
  };

  demos[28] = {
    title: '镜像接缝为何要分开累加切线？',
    hint: '固定第二条 UV 边为 (0, 1)，改变第一条边的横纵增量。右图将切线归一化后画出方向。把 s₁ 调到 0，看看为什么必须跳过退化三角形。',
    controls: [['第一条边 s₁', -1, 1, 0.1, -1, ''], ['第一条边 t₁', -1, 1, 0.1, 0, '']],
    draw(c, [s, v], t) {
      center(c, 197, 35, 'UV 平面  ·  det = ' + s.toFixed(1));
      center(c, 594, 35, '空间平面  ·  E₁ 向右，E₂ 向上');
      for (const x of [197, 594]) {
        for (let i = -2; i <= 2; i++) {
          const color = i ? grid : muted;
          line(c, x - 130, 178 + 55 * i, x + 130, 178 + 55 * i, color, 1);
          line(c, x + 55 * i, 68, x + 55 * i, 288, color, 1);
        }
      }
      c.fillStyle = s < 0 ? '#ffbf763d' : '#80dfc23d';
      c.beginPath();
      c.moveTo(197, 178);
      c.lineTo(197 + 110 * s, 178 - 110 * v);
      c.lineTo(197, 68);
      c.fill();
      arrow(c, 197, 178, 0, -110, blue);
      if (s || v) arrow(c, 197, 178, 110 * s, -110 * v, gold, t / 2 % 1);
      dot(c, 197, 178, 5, pale);
      center(c, 197, 332, s === 0 ? '面积为零，跳过' : s < 0 ? '反向绕序' : '正向绕序', s === 0 ? red : gold);
      arrow(c, 594, 178, 124, 0, mint, t / 2 % 1);
      if (s) {
        const length = Math.sign(s) * 103 / Math.hypot(1, v);
        arrow(c, 594, 178, length, v * length, gold, t / 2 % 1);
      }
      dot(c, 594, 178, 5, pale);
      center(c, 498, 332, '参考 T = E₁', mint);
      center(c, 677, 332, s ? '当前 T' : '无有效 T', gold);
      if (!s) return '行列式 s₁ × 1 − 0 × t₁ = 0，无法解出切线，跳过这张三角形的贡献。';
      const pair = (x, y) => '(' + x.toFixed(2) + ', ' + (y || 0).toFixed(2) + ')';
      return 'T = (E₁ − t₁E₂) / s₁ = ' + pair(1 / s, -v / s) + '。' +
        (s === -1 && !v ? '与参考切线相加正好为零，分组可保留两个方向。' :
          s < 0 ? '绕序相反，使用独立副本。' : '绕序相同，可与参考切线累加。');
    }
  };

  demos[29] = {
    title: '一条斜纹与一颗亮点差在哪里？',
    hint: '中心亮度固定为 0.50。把斜纹两端从 0.50 降到背景亮度，观察四个方向的变化。橙框标出正在比较的一对邻点。',
    controls: [['斜纹两端亮度', 0.2, 0.6, 0.01, 0.5, ''], ['背景亮度', 0.2, 0.5, 0.01, 0.4, '']],
    draw(c, [ends, bg], t) {
      const active = Math.floor(t / 1.25) % 4;
      const pairs = [[3, 5], [1, 7], [0, 8], [2, 6]];
      const value = i => i === 4 ? 0.5 : i === 0 || i === 8 ? ends : bg;
      for (let i = 0; i < 9; i++) {
        const x = 33 + 98 * (i % 3), y = 35 + 98 * Math.floor(i / 3);
        const l = value(i), gray = Math.round(l * 255);
        box(c, x, y, 92, 92, 'rgb(' + [gray, gray, gray].join(',') + ')');
        if (i === 4 || pairs[active].includes(i)) {
          c.strokeStyle = i === 4 ? mint : gold;
          c.lineWidth = 4;
          c.strokeRect(x, y, 92, 92);
        }
        center(c, x + 46, y + 53, l.toFixed(2), l >= 0.48 ? '#061718' : '#fff', 22);
      }
      const contrasts = pairs.map(([i]) => 0.5 - value(i));
      const across = Math.max(...contrasts) * Math.sign(0.5 - bg);
      const along = Math.min(...contrasts.map(Math.abs));
      const score = Math.max(0, across - along);
      ink(c, 371, 41, '方向');
      ink(c, 493, 41, '两侧平均绝对差');
      ['水平', '竖直', '左上 ↘', '右上 ↙'].forEach((name, i) => {
        const y = 88 + 46 * i, color = i === active ? gold : muted;
        ink(c, 370, y, name, color);
        box(c, 484, y - 16, 202, 19, grid);
        box(c, 484, y - 16, 202 * Math.abs(contrasts[i]) / 0.3, 19, color);
        ink(c, 761, y, Math.abs(contrasts[i]).toFixed(2), color, 21, 'right');
      });
      line(c, 370, 252, 761, 252, grid, 2);
      ink(c, 370, 286, '横跨 ' + across.toFixed(2) + '    沿线 ' + along.toFixed(2), muted);
      ink(c, 370, 328, '细纹分数  ' + score.toFixed(2), mint, 25);
      return 'line = max(' + across.toFixed(2) + ' − ' + along.toFixed(2) + ', 0) = ' + score.toFixed(2) + '。' +
        (score < 1e-9 ? '没有足够的方向证据。' : '斜向起伏更小。实际增益还受亮度范围和透明边缘限制。');
    }
  };

  demos[30] = {
    title: '把三个图层交给几条线程？',
    hint: '固定高度 600。每行三条色带对应同一段颜色、反照率和法线。白刻度是每隔 16,384 像素的取消检查点。调节宽度，观察增加线程的门槛。',
    controls: [['图像宽度', 128, 1600, 1, 960, ' 像素'], ['可用线程 C', 1, 8, 1, 4, '']],
    draw(c, [width, cores], t) {
      const n = width * 600, chunks = Math.floor(n / 131072);
      const workers = Math.max(1, Math.min(cores, 4, chunks)), size = Math.ceil(n / workers);
      const done = Math.min(size, Math.floor(t % 5 * size / 4));
      ink(c, 34, 37, 'N = ' + count(n) + '  ·  ⌊N / 131,072⌋ = ' + chunks);
      ink(c, 763, 37, '使用 ' + workers + ' 条线程', mint, 21, 'right');
      for (let i = 0; i < 4; i++) {
        const y = 85 + i * 61;
        if (i >= workers) {
          ink(c, 34, y + 6, '空闲', muted);
          line(c, 151, y, 760, y, grid, 2);
          continue;
        }
        const length = Math.min(n - i * size, size);
        ink(c, 34, y + 6, i ? '线程 ' + (i + 1) : '当前线程');
        [mint, gold, blue].forEach((color, j) => {
          box(c, 151, y - 18 + j * 13, 461 * length / size, 9, grid);
          box(c, 151, y - 18 + j * 13, 461 * Math.min(done, length) / size, 9, color);
        });
        for (let pixel = 0; pixel < length; pixel += 16384) {
          const x = 151 + 461 * pixel / size;
          line(c, x, y - 21, x, y + 20, pale, 1);
        }
        ink(c, 762, y + 6, count(length) + ' 像素', muted, 20, 'right');
      }
      center(c, 400, 333, done === size ? '全部完成，可以交给 OIDN' :
        '各块同步整理  ·  ' + Math.floor(100 * done / size) + '%', done === size ? mint : pale);
      return '每块最多 ⌈' + count(n) + ' / ' + workers + '⌉ = ' + count(size) +
        ' 像素。只并行整理输入。实测预处理占原 CPU 全段约 1.47%，线程数无法直接换算为整段加速比。';
    }
  };
})();
