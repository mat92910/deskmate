# Puts a finished version where everybody's copy finds it: publish.py [--dry FOLDER] "What's new, in a line or two"
# (after share/make.sh). The packages go on the project's public page as its newest release, together with update.json: the list
# that running copies read (src/update.rs). The files they fetch are in a release of their own, "parts"; an avatar that
# hasn't changed isn't sent again. share/avatars.json remembers every file an avatar has ever been, so that updates only
# take the place of ours, never of one somebody has changed. Commit it afterwards.
# --dry: nothing is sent; the page is laid out in FOLDER as it would be (PAGE says where it will be served from).
import hashlib,json,os,re,shutil,subprocess,sys,tempfile
REPO='mat92910/deskmate'; PAGE=os.environ.get('PAGE',f'https://github.com/{REPO}/releases')
os.chdir(os.path.join(os.path.dirname(os.path.abspath(__file__)),'..'))
a=sys.argv[1:]; dry=a.pop(1) if a and a[0]=='--dry' else None; a=[x for x in a if x!='--dry']; news=a[0] if a else sys.exit('say what is new')
V=re.search(r'^version = "(.*?)"',open('Cargo.toml').read(),re.M)[1]; OUT='To send to friends'; NAMES=['Medea','Sora','Joeph','Erune']
sha=lambda p:hashlib.sha256(open(p,'rb').read()).hexdigest()
gh=lambda *x:subprocess.run(['gh',*x,'-R',REPO],check=True,capture_output=True,text=True).stdout
packs=[f'{OUT}/deskmate-{V}-linux.tar.gz',f'{OUT}/deskmate-{V}-windows.zip']; apps={s:f'{OUT}/for updates/deskmate-{V}-{s}-app.tar.gz' for s in('linux','windows')}
for p in(*packs,*apps.values()): os.path.exists(p) or sys.exit(f'missing: {p} (run share/make.sh first)')
tmp=tempfile.mkdtemp(); subprocess.run([sys.executable,'share/avatars.py',tmp,*[n+'.vrm' for n in NAMES]],check=True,stdout=subprocess.DEVNULL)
book=json.load(open('share/avatars.json')) if os.path.exists('share/avatars.json') else {}
part=lambda p,n:dict(url=f'{PAGE}/download/parts/{n}',size=os.path.getsize(p),sha256=sha(p))
send={os.path.basename(p):p for p in apps.values()}; avatars=[]
for n in NAMES:
    p=f'{tmp}/{n}.vrm'; now=sha(p); own=sha(n+'.vrm'); b=book.setdefault(n,dict(since=V,files=[]))
    b['files']+=[h for h in(now,own) if h not in b['files']]      # (own: the copy install.sh puts in place from the source)
    f=f'{n}-{now[:12]}.vrm'; send[f]=p; avatars.append(dict(name=n+'.vrm',**part(p,f),since=b['since'],same=[own],older=[h for h in b['files'] if h not in(now,own)]))
up=f'{tmp}/update.json'; json.dump(dict(version=V,news=news,app={s:part(p,os.path.basename(p)) for s,p in apps.items()},avatars=avatars),open(up,'w'),indent=1)
notes=f'''{news}

**Which file do I need?** (under **Assets** below)

| Your computer | File |
| --- | --- |
| Steam Machine, Steam Deck (SteamOS 3.8 or later), CachyOS, or other Linux with KDE Plasma on Wayland | `deskmate-{V}-linux.tar.gz` |
| Windows 10 or 11 | `deskmate-{V}-windows.zip` |

Unpack it and open `READ ME FIRST.txt`: it says how to start. Already have Deskmate 1.15.0 or later? Right-click its icon in the taskbar and choose **Update now** instead.

The avatars are for your own use: please don't pass them on or sell them.
'''
if dry:
    for d in('download/parts','latest/download'): os.makedirs(f'{dry}/{d}',exist_ok=True)
    for n,p in send.items(): shutil.copy(p,f'{dry}/download/parts/{n}')
    shutil.copy(up,f'{dry}/latest/download/update.json'); print('laid out in',dry); sys.exit()
json.dump(book,open('share/avatars.json','w'),indent=1)
rel=json.loads(gh('release','list','--json','tagName')); tags=[r['tagName'] for r in rel]
'v'+V in tags and sys.exit(f'{V} is out already')
if 'parts' not in tags: gh('release','create','parts','--prerelease','--latest=false','--title','Parts for the built-in updater','--notes','The app fetches these by itself when you choose "Update now". Nothing here has to be downloaded by hand: the packages are under **Latest**.')
there={x['name'] for x in json.loads(gh('release','view','parts','--json','assets'))['assets'] if x['state']=='uploaded'}
new=[]
for n,p in send.items():
    if n not in there: q=f'{tmp}/up/{n}'; os.makedirs(tmp+'/up',exist_ok=True); shutil.copy(p,q); new.append(q)
if new: gh('release','upload','parts','--clobber',*new)
# (everything has to be there before anyone hears of it)
gh('release','create','v'+V,*packs,up,'--draft','--title',f'Deskmate {V}','--notes',notes); gh('release','edit','v'+V,'--draft=false','--latest')
print(f'{V} is out: {PAGE}/tag/v{V}; new parts: {[os.path.basename(n) for n in new]}'); shutil.rmtree(tmp)
