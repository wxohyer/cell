// 在完整 Git 历史中运行 node docs/pathtrace/check-sources.cjs，无需浏览器或联网。
const {execFileSync} = require('node:child_process');
const fs = require('node:fs');
const assert = require('node:assert/strict');
const lessons = {};
let count = 0, notes = 0;
for (let n = 1; n <= 4; n++) {
  const file = __dirname + '/source' + n + '.js';
  require('node:vm').runInNewContext(fs.readFileSync(file, 'utf8'), {lessons}, {filename:file});
}
assert.equal(Object.keys(lessons).length, 33);
for (let id = 1; id <= 33; id++) {
  const lesson = lessons[id];
  assert(lesson?.blocks.length && lesson.math && lesson.why, '缺少内容 ' + id);
  for (const b of lesson.blocks) {
    const ref = b.rev + ':' + b.path;
    assert(/^[a-f0-9]{7,40}$/.test(b.rev), ref);
    const text = execFileSync('git', ['show', ref], {
      cwd: __dirname, encoding:'utf8', maxBuffer:16*1024*1024
    }).split(/\r?\n/);
    const start = b.line - 1, lines = b.code.split('\n');
    assert(Number.isInteger(start) && start >= 0 && b.code.trim(), ref);
    lines.forEach((s,i) => assert.equal(s,text[start+i],ref+' L'+(b.line+i)));
    for (const [line, note] of b.notes) {
      assert(Number.isInteger(line) && line >= 1 && line <= lines.length && note.trim(), ref);
      notes++;
    }
    count++;
  }
}
console.log('33 节 · '+ count +' 段历史原文 · '+ notes +' 条注释，校验通过');
