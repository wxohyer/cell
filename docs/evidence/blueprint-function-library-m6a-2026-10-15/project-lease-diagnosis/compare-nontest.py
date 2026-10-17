from pathlib import Path
import re,json,hashlib
q=Path(__file__).parent
old=(q/'lease.before.rs').read_text();new=Path('/Volumes/App/worktrees/09ff/Cell/project/src/lease.rs').read_text()
def production(text):
    text=text[:text.index('#[cfg(test)]\nmod tests')]
    # Strip exactly the cfg(test) additions, preserving the surrounding real worker.
    text=re.sub(r'#\[cfg\(test\)\]\s*#\[derive\(Default\)\]\s*struct LeaseHeartbeatTestProgress\s*\{[^}]*\}', '', text)
    while '#[cfg(test)]' in text:
        a=text.index('#[cfg(test)]');b=a+len('#[cfg(test)]')
        while text[b].isspace(): b+=1
        if text[b]=='{':
            depth=1;c=b+1
            while depth:
                depth+=(text[c]=='{')-(text[c]=='}');c+=1
        elif text.startswith('let ',b): c=text.index(';',b)+1
        elif text.startswith('test_progress:',b) or text.startswith('test_progress,',b): c=text.index('\n',b)
        else: raise AssertionError(text[b:b+60])
        text=text[:a]+text[c:]
    return ''.join(text.split())
a,b=production(old),production(new)
assert a==b, 'non-test worker tokens changed'
result={'nontest_production_equal_ignoring_whitespace':True,'original_sha256':hashlib.sha256(old.encode()).hexdigest(),'current_sha256':hashlib.sha256(new.encode()).hexdigest(),'normalized_production_sha256':hashlib.sha256(a.encode()).hexdigest()}
(q/'nontest-comparison.json').write_text(json.dumps(result,indent=2)+'\n');print(json.dumps(result))
