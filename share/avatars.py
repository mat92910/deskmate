# Copies of the avatars for friends: their label lets the people they're given to use them. avatars.py OUT FILES...
import json,struct,sys,os
out=sys.argv[1]
for f in sys.argv[2:]:
    b=open(f,'rb').read(); n=struct.unpack('<I',b[12:16])[0]; g=json.loads(b[20:20+n]); m=g['extensions']['VRM']['meta']
    m['allowedUserName']='ExplicitlyLicensedPerson'; m['otherPermissionUrl']=''; m.setdefault('contactInformation','')
    j=json.dumps(g,separators=(',',':'),ensure_ascii=False).encode(); j+=b' '*(-len(j)%4); rest=b[20+n:]
    o=os.path.join(out,os.path.basename(f)); open(o,'wb').write(struct.pack('<4sII',b'glTF',2,20+len(j)+len(rest))+struct.pack('<I4s',len(j),b'JSON')+j+rest); print(os.path.basename(f),m['author'],m['allowedUserName'],m['licenseName'])
