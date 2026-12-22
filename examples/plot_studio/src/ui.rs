pub const XML: &str = r#"<SizeBox id="root" padding="0" width="1280" height="820">
  <VBox class="app-shell" padding="12" spacing="10">
    <HBox class="header-bar" spacing="12">
      <VBox spacing="1" padding="0" slot-grow="1">
        <Label class="app-title">Cell · Plot Studio</Label>
        <Label class="app-subtitle">蓝图 MathExpression 实时驱动 · 拖动平移 · 滚轮缩放 · 双击复位 · 拖动曲线探针点</Label>
      </VBox>
      <HBox spacing="8" padding="0">
        <SegmentedControl id="tick-mode" shape="round" size="small" bind="ui.tick_mode" semantics-label="刻度模式">
          <Item key="axes" text="沿轴"/>
          <Item key="frame" text="边框"/>
        </SegmentedControl>
        <SegmentedControl id="theme-mode" shape="round" size="small" bind="ui.theme_mode" semantics-label="主题切换">
          <Item key="dark" text="深色"/>
          <Item key="light" text="浅色"/>
        </SegmentedControl>
      </HBox>
    </HBox>

    <HBox class="workspace-row" spacing="12" slot-width="100%" slot-grow="1">
      <Plot id="plot" tick-placement="axes" slot-height="100%" slot-grow="1"/>

      <SizeBox width="388" padding="0" slot-height="100%">
        <ScrollView id="side-scroll" padding="0" horizontal-scroll="false">
          <VBox class="rail" spacing="8" padding="0">
            <Frame class="card">
              <VBox spacing="4" padding="10">
                <HBox spacing="6" padding="0">
                  <Label class="section-label" slot-grow="1">主公式 · MathExpression</Label>
                  <SegmentedControl id="formula-mode" shape="round" size="small" bind="ui.formula_mode" semantics-label="公式显示模式">
                    <Item key="symbol" text="符号"/>
                    <Item key="value" text="代入"/>
                  </SegmentedControl>
                </HBox>
                <ScrollView slot-width="100%" slot-height="44px" horizontal-scroll="true" vertical-scroll="false">
                  <MathFormula id="hero-formula" font-size="22">y = a x^{2} + b x + c</MathFormula>
                </ScrollView>
                <Label class="mono-muted" bind="pins.summary"/>
              </VBox>
            </Frame>

            <Frame class="card">
              <VBox spacing="6" padding="10">
                <Label class="section-label">动态参数 · 自动从蓝图引脚提取</Label>

                <VBox spacing="2" padding="0">
                  <HBox spacing="6" padding="0">
                    <Label class="param-name-a" bind="p0.name"/>
                    <Label class="param-val" bind="p0.val" slot-grow="1"/>
                    <Button id="play-p0" class="play-btn" text="▶" on-click="toggle_p0"/>
                  </HBox>
                  <Slider id="slider-p0" class="param-slider" min="-5" max="5" step="0.05" value="0.5" bind="p0.num" slot-width="100%"/>
                </VBox>

                <VBox spacing="2" padding="0">
                  <HBox spacing="6" padding="0">
                    <Label class="param-name-b" bind="p1.name"/>
                    <Label class="param-val" bind="p1.val" slot-grow="1"/>
                    <Button id="play-p1" class="play-btn" text="▶" on-click="toggle_p1"/>
                  </HBox>
                  <Slider id="slider-p1" class="param-slider" min="-5" max="5" step="0.05" value="-1.0" bind="p1.num" slot-width="100%"/>
                </VBox>

                <VBox spacing="2" padding="0">
                  <HBox spacing="6" padding="0">
                    <Label class="param-name-c" bind="p2.name"/>
                    <Label class="param-val" bind="p2.val" slot-grow="1"/>
                    <Button id="play-p2" class="play-btn" text="▶" on-click="toggle_p2"/>
                  </HBox>
                  <Slider id="slider-p2" class="param-slider" min="-5" max="5" step="0.05" value="-1.5" bind="p2.num" slot-width="100%"/>
                </VBox>
              </VBox>
            </Frame>

            <Frame class="card">
              <VBox spacing="6" padding="10">
                <Label class="section-label">教学场景预设 · 曲线形变过渡</Label>
                <WrapBox spacing="6" padding="0">
                  <Button class="preset-btn" text="经典抛物线" on-click="preset:classic"/>
                  <Button class="preset-btn" text="投篮弧线" on-click="preset:arc"/>
                  <Button class="preset-btn" text="三角调幅" on-click="preset:wave"/>
                  <Button class="preset-btn" text="渐近线" on-click="preset:asymptote"/>
                  <Button class="preset-btn" text="阻尼振荡" on-click="preset:damped"/>
                  <Button class="preset-btn" text="对数与根式" on-click="preset:log_sqrt"/>
                </WrapBox>
              </VBox>
            </Frame>

            <Frame class="card">
              <VBox spacing="6" padding="10">
                <Label class="section-label">多曲线表达式 · 实时解析</Label>

                <HBox spacing="6" padding="0">
                  <Switch id="vis-f" size="small" checked="true" bind="vis.f"/>
                  <Label class="curve-tag-f">f(x)</Label>
                  <TextInput id="expr-f" class="expr-input" bind="expr.f" placeholder="例如 y = a*x^2 + b*x + c" slot-grow="1"/>
                </HBox>

                <HBox spacing="6" padding="0">
                  <Switch id="vis-g" size="small" checked="true" bind="vis.g"/>
                  <Label class="curve-tag-g">g(x)</Label>
                  <TextInput id="expr-g" class="expr-input" bind="expr.g" placeholder="例如 y = 1.5*sin(x)" slot-grow="1"/>
                </HBox>

                <HBox spacing="6" padding="0">
                  <Switch id="vis-h" size="small" checked="false" bind="vis.h"/>
                  <Label class="curve-tag-h">h(x)</Label>
                  <TextInput id="expr-h" class="expr-input" bind="expr.h" placeholder="例如 y = 1/(x - 1)" slot-grow="1"/>
                </HBox>

                <Label class="status-line" bind="expr.status"/>
              </VBox>
            </Frame>

            <Frame class="card">
              <VBox spacing="6" padding="10">
                <Label class="section-label">探针切线 · 关键点 · 画布选项</Label>
                <Label class="mono-readout" bind="probe.readout"/>
                <HBox spacing="10" padding="0">
                  <HBox spacing="6" padding="0" slot-grow="1">
                    <Switch id="opt-equal" size="small" checked="false" bind="opt.equal"/>
                    <Label class="opt-label">1:1 比例</Label>
                  </HBox>
                  <HBox spacing="6" padding="0" slot-grow="1">
                    <Switch id="opt-morph" size="small" checked="true" bind="opt.morph"/>
                    <Label class="opt-label">形变过渡</Label>
                  </HBox>
                </HBox>
                <HBox spacing="10" padding="0">
                  <HBox spacing="6" padding="0" slot-grow="1">
                    <Switch id="opt-probe" size="small" checked="true" bind="opt.probe"/>
                    <Label class="opt-label">探针切线</Label>
                  </HBox>
                  <HBox spacing="6" padding="0" slot-grow="1">
                    <Switch id="opt-keypoints" size="small" checked="true" bind="opt.keypoints"/>
                    <Label class="opt-label">关键点</Label>
                  </HBox>
                </HBox>
                <HBox spacing="8" padding="0">
                  <Button class="action-btn" text="平滑复位" on-click="reset_view" slot-grow="1"/>
                  <Button class="action-btn" text="适配曲线" on-click="fit_data" slot-grow="1"/>
                </HBox>
              </VBox>
            </Frame>
          </VBox>
        </ScrollView>
      </SizeBox>
    </HBox>
  </VBox>
</SizeBox>"#;

pub const CSS: &str = r#"
VBox.app-shell {
  background: token(color.canvas);
}
HBox.header-bar {
  padding: 2 4;
}
Label.app-title {
  font-size: 18;
  padding: 0;
  color: token(color.text);
}
Label.app-subtitle {
  font-size: 11.5;
  padding: 0;
  color: token(color.muted);
}
Frame.card {
  padding: 0;
  background: token(color.surface);
  border-color: token(color.border);
  border-width: 1;
  corner-radius: 12;
}
Label.section-label {
  font-size: 11;
  padding: 0;
  color: token(color.muted);
}
Label.mono-muted {
  font-size: 11;
  padding: 0;
  color: token(color.muted);
}
Label.mono-readout {
  font-size: 11.5;
  padding: 0;
  color: token(color.text);
}
Label.param-name-a {
  font-size: 12.5;
  padding: 0;
  color: #5b9dff;
}
Label.param-name-b {
  font-size: 12.5;
  padding: 0;
  color: #f2b04a;
}
Label.param-name-c {
  font-size: 12.5;
  padding: 0;
  color: #3ecf9a;
}
Label.param-val {
  font-size: 12;
  padding: 0;
  min-width: 64;
  color: token(color.text);
}
Label.curve-tag-f {
  font-size: 12;
  padding: 0;
  color: #5b9dff;
}
Label.curve-tag-g {
  font-size: 12;
  padding: 0;
  color: #b18cff;
}
Label.curve-tag-h {
  font-size: 12;
  padding: 0;
  color: #ff8a66;
}
Label.opt-label {
  font-size: 12;
  padding: 0;
  color: token(color.text);
}
Label.status-line {
  font-size: 11;
  padding: 0;
  color: token(color.muted);
}
Slider.param-slider {
  height: 22;
}
TextInput.expr-input {
  height: 28;
}
Button.play-btn {
  width: 28;
  height: 22;
  font-size: 10.5;
}
Button.preset-btn {
  width: 108;
  height: 28;
  font-size: 11.5;
}
Button.action-btn {
  height: 28;
  font-size: 11.5;
}
"#;
