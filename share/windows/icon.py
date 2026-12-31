# medea.ico and the .rc file for the Windows program: icon.py ICO_DIR VERSION
import sys; from PIL import Image
d,v=sys.argv[1:3]; im=Image.open('assets/medea.png').convert('RGBA'); im.save(f'{d}/medea.ico',sizes=[(n,n) for n in(16,20,24,32,40,48,64,128,256)]); q=v.replace('.',',')+',0'
open(f'{d}/medea.rc','w').write(f'''1 ICON "medea.ico"
1 VERSIONINFO
FILEVERSION {q}
PRODUCTVERSION {q}
FILEOS 0x40004
FILETYPE 1
BEGIN
 BLOCK "StringFileInfo"
 BEGIN
  BLOCK "040904B0"
  BEGIN
   VALUE "FileDescription", "Deskmate"
   VALUE "FileVersion", "{v}"
   VALUE "InternalName", "deskmate"
   VALUE "OriginalFilename", "Deskmate.exe"
   VALUE "ProductName", "Deskmate"
   VALUE "ProductVersion", "{v}"
  END
 END
 BLOCK "VarFileInfo"
 BEGIN
  VALUE "Translation", 0x409, 1200
 END
END
''')
