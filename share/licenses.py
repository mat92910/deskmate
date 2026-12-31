# The licences of everything built into the program: licenses.py TARGET OUT
import json,subprocess,sys,os,glob
target,out=sys.argv[1:3]
m=json.loads(subprocess.run(['cargo','metadata','--offline','--format-version','1','--filter-platform',target],capture_output=True,text=True,check=True).stdout)
by={p['id']:p for p in m['packages']}; nodes={n['id']:n for n in m['resolve']['nodes']}; todo=[m['resolve']['root']]; seen=set()
while todo:
    i=todo.pop()
    if i in seen: continue
    seen.add(i)
    for d in nodes[i]['deps']:
        if any(k['kind'] is None for k in d['dep_kinds']): todo.append(d['pkg'])   # (not what's only needed for building or testing)
texts={}; lines=[]; bare=[]
for p in sorted((by[i] for i in seen if by[i]['source']),key=lambda p:p['name']):
    d=os.path.dirname(p['manifest_path']); fs=sorted(f for f in glob.glob(d+'/*')+glob.glob(d+'/LICENSES/*') if os.path.isfile(f) and any(k in os.path.basename(f).upper() for k in('LICENSE','LICENCE','COPYING','NOTICE','COPYRIGHT','UNLICENSE')) and not f.endswith(('.rs','.toml')))
    lines.append(f"{p['name']} {p['version']}: {p['license'] or 'see below'}  {p['repository'] or ''}")
    if not fs: bare.append(p['name'])
    for f in fs: texts.setdefault(open(f,encoding='utf8',errors='replace').read().strip(),[]).append(p['name'])
with open(out,'w') as f:
    f.write('Deskmate is built with these open source libraries. Thank you to everyone who made them.\n\n'+'\n'.join(lines)+'\n')
    for t,n in texts.items(): f.write('\n\n'+'='*100+'\n'+', '.join(sorted(set(n)))+'\n'+'='*100+'\n\n'+t+'\n')
print(len(lines),'libraries,',len(texts),'texts; without a text of their own:',len(bare),bare[:12])
