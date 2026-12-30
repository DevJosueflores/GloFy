/* Instalador da GloFy IDE para Windows x86-64.
   Executavel PE nativo (kernel32 apenas, sem libc): le o pacote ZIP
   (metodo stored) anexado ao fim do proprio .exe e instala em
   %LOCALAPPDATA%\GloFyIDE, criando atalho .bat na Area de Trabalho. */
typedef unsigned int u32;
typedef unsigned short u16;
typedef unsigned char u8;
typedef void *HANDLE;
typedef unsigned long long u64;

__declspec(dllimport) HANDLE __stdcall CreateFileA(const char *, u32, u32, void *, u32, u32, HANDLE);
__declspec(dllimport) int __stdcall ReadFile(HANDLE, void *, u32, u32 *, void *);
__declspec(dllimport) int __stdcall WriteFile(HANDLE, const void *, u32, u32 *, void *);
__declspec(dllimport) int __stdcall CloseHandle(HANDLE);
__declspec(dllimport) u32 __stdcall GetFileSize(HANDLE, u32 *);
__declspec(dllimport) u32 __stdcall SetFilePointer(HANDLE, long, long *, u32);
__declspec(dllimport) int __stdcall CreateDirectoryA(const char *, void *);
__declspec(dllimport) u32 __stdcall GetEnvironmentVariableA(const char *, char *, u32);
__declspec(dllimport) u32 __stdcall GetModuleFileNameA(HANDLE, char *, u32);
__declspec(dllimport) HANDLE __stdcall GetStdHandle(u32);
__declspec(dllimport) void __stdcall ExitProcess(u32);
__declspec(dllimport) void * __stdcall VirtualAlloc(void *, u64, u32, u32);

#define GENERIC_READ 0x80000000u
#define GENERIC_WRITE 0x40000000u
#define CREATE_ALWAYS 2
#define OPEN_EXISTING 3
#define FILE_ATTRIBUTE_NORMAL 0x80
#define INVALID_HANDLE ((HANDLE)(long long)-1)

void __chkstk(void){} /* pilha pequena, sem libc */
static int slen(const char *s){int n=0;while(s[n])n++;return n;}
static void scopy(char *d,const char *s){int i=0;while(s[i]){d[i]=s[i];i++;}d[i]=0;}
static void scat(char *d,const char *s){int n=slen(d),i=0;while(s[i])d[n++]=s[i++];d[n]=0;}
static void print(const char *s){u32 w;WriteFile(GetStdHandle((u32)-11),s,(u32)slen(s),&w,0);}
static u32 rd32(const u8 *p){return p[0]|(p[1]<<8)|(p[2]<<16)|((u32)p[3]<<24);}
static u16 rd16(const u8 *p){return p[0]|(p[1]<<8);}

static void mkdirs(char *path){
  for(int i=3;path[i];i++){
    if(path[i]=='\\'){path[i]=0;CreateDirectoryA(path,0);path[i]='\\';}
  }
}

int mainCRTStartup(void){
  char self[1024], dest[1024], tmp[1024];
  print("GloFy IDE - instalador para Windows\r\n");
  print("Criada pelo Desenvolvedor Josue Flores no dia 29/12/2026.\r\n\r\n");
  if(!GetModuleFileNameA(0,self,sizeof(self))){print("Erro: nao achei o instalador.\r\n");ExitProcess(1);}
  if(!GetEnvironmentVariableA("LOCALAPPDATA",dest,sizeof(dest))) scopy(dest,"C:\\GloFyIDE");
  else scat(dest,"\\GloFyIDE");
  scopy(tmp,dest); mkdirs(tmp); CreateDirectoryA(dest,0);

  HANDLE f=CreateFileA(self,GENERIC_READ,1,0,OPEN_EXISTING,FILE_ATTRIBUTE_NORMAL,0);
  if(f==INVALID_HANDLE){print("Erro: nao consegui ler o pacote.\r\n");ExitProcess(1);}
  u32 size=GetFileSize(f,0);
  u8 *buf=(u8*)VirtualAlloc(0,size,0x3000,0x04);
  if(!buf){print("Erro: sem memoria.\r\n");ExitProcess(1);}
  u32 got=0,total=0;
  while(total<size && ReadFile(f,buf+total,size-total,&got,0) && got) total+=got;
  CloseHandle(f);
  /* rodape: "GLOFYIDE" + offset u32 + tamanho u32 */
  const u8 *foot=buf+size-16;
  const char *magic="GLOFYIDE";
  for(int i=0;i<8;i++) if(foot[i]!=(u8)magic[i]){print("Erro: pacote invalido.\r\n");ExitProcess(1);}
  u32 off=rd32(foot+8), plen=rd32(foot+12);
  const u8 *zip=buf+off; u32 pos=0; int files=0;
  while(pos+30<=plen && rd32(zip+pos)==0x04034b50u){
    u16 method=rd16(zip+pos+8);
    u32 csize=rd32(zip+pos+18);
    u16 nlen=rd16(zip+pos+26), elen=rd16(zip+pos+28);
    if(method!=0){print("Erro: metodo de pacote nao suportado.\r\n");ExitProcess(1);}
    char name[512]; int ni=0;
    for(int i=0;i<nlen && ni<500;i++){char c=(char)zip[pos+30+i]; name[ni++]=(c=='/')?'\\':c;}
    name[ni]=0;
    const u8 *data=zip+pos+30+nlen+elen;
    if(ni>0 && name[ni-1]!='\\'){
      char out[1024]; scopy(out,dest); scat(out,"\\"); scat(out,name);
      scopy(tmp,out); mkdirs(tmp);
      HANDLE o=CreateFileA(out,GENERIC_WRITE,0,0,CREATE_ALWAYS,FILE_ATTRIBUTE_NORMAL,0);
      if(o==INVALID_HANDLE){print("Erro ao escrever: ");print(out);print("\r\n");ExitProcess(1);}
      u32 w=0,done=0;
      while(done<csize && WriteFile(o,data+done,csize-done,&w,0) && w) done+=w;
      CloseHandle(o); files++;
    }
    pos+=30+nlen+elen+csize;
  }
  /* atalho na Area de Trabalho */
  char desk[1024];
  if(GetEnvironmentVariableA("USERPROFILE",desk,sizeof(desk))){
    scat(desk,"\\Desktop\\GloFy IDE.bat");
    HANDLE o=CreateFileA(desk,GENERIC_WRITE,0,0,CREATE_ALWAYS,FILE_ATTRIBUTE_NORMAL,0);
    if(o!=INVALID_HANDLE){
      char line[1200]; scopy(line,"@echo off\r\ncall \""); scat(line,dest);
      scat(line,"\\GloFy-IDE.bat\"\r\n");
      u32 w; WriteFile(o,line,(u32)slen(line),&w,0); CloseHandle(o);
    }
  }
  print("Instalado em: "); print(dest); print("\r\n");
  print("Arquivos instalados. Abra pelo atalho 'GloFy IDE' na Area de Trabalho\r\n");
  print("ou pelo arquivo GloFy-IDE.bat dentro da pasta instalada.\r\n");
  (void)files;
  ExitProcess(0);
  return 0;
}
