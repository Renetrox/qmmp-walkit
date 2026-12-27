// SPDX-License-Identifier: GPL-3.0-or-later
#pragma once
#include <QListWidget>
#include <QLabel>
#include <QPushButton>
#include <QBoxLayout>
#include <QFileSystemWatcher>
#include <QXmlStreamReader>
#include <QImageReader>
#include <QBuffer>
#include <QDesktopServices>
#include <QUrl>
#include <QShortcut>

extern "C" bool wal_member(const char*,size_t,const char*,void*);
extern "C" void wal_copy_member(void *out,const char *p,size_t len){
 *static_cast<QByteArray*>(out)=QByteArray(p,qsizetype(len));
}
struct WalInfo {
 QString name,author;
 QIcon icon;
 bool valid=false;
 explicit WalInfo(const QString &path){
  name=QFileInfo(path).completeBaseName();
  const auto data=readFile(path);
  QByteArray xml;
  if(data.isEmpty()||!wal_member(data.constData(),data.size(),"skin.xml",&xml))return;
  QXmlStreamReader reader(xml);
  reader.setEntityExpansionLimit(1024);
  QString shot;
  while(!reader.atEnd()){
   reader.readNext();
   if(!reader.isStartElement())continue;
   auto tag=reader.name().toString().toLower();
   if(tag=="winampabstractionlayer"||tag=="wasabixml"||tag=="skin")valid=true;
   if(tag!="skininfo")continue;
   valid=true;
   while(reader.readNextStartElement()){
    auto key=reader.name().toString().toLower();
    auto value=reader.readElementText(QXmlStreamReader::IncludeChildElements).simplified().left(256);
    if(key=="name"&&!value.isEmpty())name=value;
    if(key=="author")author=value;
    if(key=="screenshot")shot=value;
   }
   break;
  }
  for(auto candidate:{shot,QString("screenshot.png"),QString("preview.png"),QString("screenshot.jpg")}){
   QByteArray img;
   if(candidate.isEmpty()||!wal_member(data.constData(),data.size(),candidate.toUtf8(),&img))continue;
   QBuffer buffer(&img);buffer.open(QIODevice::ReadOnly);
   QImageReader r(&buffer);
   if(!QList<QByteArray>{"png","jpeg","bmp","gif","webp"}.contains(r.format()))continue;
   QSize size=r.size();
   if(!size.isValid()||size.isEmpty()||qint64(size.width())*size.height()>16000000)continue;
   r.setScaledSize(size.scaled(136,74,Qt::KeepAspectRatio));
   auto image=r.read();
   if(!image.isNull()){icon=QPixmap::fromImage(image);break;}
  }
 }
};
class WalManager final:public QWidget{
 QDir dir=collectionDir();
 QListWidget *items=new QListWidget;
 QPushButton *use=new QPushButton("Aplicar");
 QPushButton *remove=new QPushButton("Eliminar…");
 QLabel *status=new QLabel;
 QFileSystemWatcher watch;
 bool startup;
 QString active()const{return settings().value("wal").toString();}
 QString path()const{return items->currentItem()?items->currentItem()->data(Qt::UserRole).toString():QString();}
 void buttons(){
  auto file=path();
  bool current=skin&&file==active();
  use->setEnabled(!file.isEmpty()&&!current);
  remove->setEnabled(!file.isEmpty()&&!current&&QFileInfo(file).absolutePath()==dir.absolutePath());
  status->setText(current?"En uso · Para eliminarla, aplica primero otra skin.":file.isEmpty()?"Instala una skin WAL para comenzar.":QFileInfo(file).fileName());
 }
 void refresh(QString select={}){
  if(select.isEmpty())select=path().isEmpty()?active():path();
  items->clear();
  QStringList files;
  for(const auto &f:dir.entryInfoList(QDir::Files|QDir::Readable|QDir::NoSymLinks,QDir::Name|QDir::IgnoreCase))
   if(f.suffix().compare("wal",Qt::CaseInsensitive)==0)files<<f.absoluteFilePath();
  if(QFileInfo(active()).isFile()&&!files.contains(active()))files.prepend(active());
  for(const auto &file:files){
   WalInfo info(file);
   QString title=info.name;
   if(skin&&file==active())title+="  ·  En uso";
   if(!info.author.isEmpty())title+="\n"+info.author;
   if(QFileInfo(file).absolutePath()!=dir.absolutePath())title+="\nArchivo externo";
   if(!info.name.isEmpty()&&info.name!=QFileInfo(file).completeBaseName())title+="\n"+QFileInfo(file).fileName();
   auto row=new QListWidgetItem(info.icon.isNull()?QIcon::fromTheme("applications-multimedia"):info.icon,title,items);
   row->setData(Qt::UserRole,file);row->setToolTip(file);row->setSizeHint(QSize(0,82));
   if(file==select)items->setCurrentItem(row);
  }
  if(!items->currentItem()&&items->count())items->setCurrentRow(0);
  buttons();
 }
 void apply(){
  auto file=path();
  if(file.isEmpty()||!use->isEnabled()||!loadWal(file))return;
  settings().sync();
  if(startup)static_cast<QDialog*>(window())->accept();
  else refresh(file);
 }
public:
 explicit WalManager(bool initial=false):startup(initial){
  setObjectName("walkitManager");
  dir.mkpath(".");
  auto layout=new QVBoxLayout(this);
  layout->addWidget(new QLabel("<b>Skins modernas de Winamp</b>"));
  auto note=new QLabel("Instala una o varias skins para añadirlas a tu colección. Haz doble clic para cambiar de diseño.");
  note->setWordWrap(true);layout->addWidget(note);
  items->setObjectName("walList");items->setIconSize(QSize(136,74));items->setTextElideMode(Qt::ElideRight);
  items->setVerticalScrollMode(QAbstractItemView::ScrollPerPixel);
  layout->addWidget(items,1);
  status->setTextFormat(Qt::PlainText);status->setWordWrap(true);layout->addWidget(status);
  auto bar=new QHBoxLayout;layout->addLayout(bar);
  auto add=new QPushButton("Instalar…");auto folder=new QPushButton("Abrir carpeta");
  for(auto b:{add,folder,remove,use}){bar->addWidget(b);b->setAutoDefault(false);}
  use->setObjectName("walApply");remove->setObjectName("walRemove");add->setObjectName("walInstall");
  connect(items,&QListWidget::currentItemChanged,this,[this]{buttons();});
  connect(items,&QListWidget::itemDoubleClicked,this,[this]{apply();});
  connect(use,&QPushButton::clicked,this,[this]{apply();});
  connect(folder,&QPushButton::clicked,this,[this]{QDesktopServices::openUrl(QUrl::fromLocalFile(dir.absolutePath()));});
  connect(add,&QPushButton::clicked,this,[this]{
   auto files=walkitOpenFiles(this,"Instalar skins modernas",QDir::homePath(),"Winamp Modern (*.wal *.WAL)");
   if(files.isEmpty())return;
   QString selected;
   for(auto f:files){
    if(!WalInfo(f).valid){QMessageBox::warning(this,"Skin no válida","No se pudo leer skin.xml en "+f);continue;}
    const auto to=collectWal(f);
    if(to.isEmpty()){QMessageBox::warning(this,"Instalar","No se pudo copiar "+f);continue;}
    selected=to;
   }
   refresh(selected);
  });
  connect(remove,&QPushButton::clicked,this,[this]{
   const auto f=path();
   if(f.isEmpty()||f==active()||QFileInfo(f).absolutePath()!=dir.absolutePath())return;
   if(QMessageBox::question(this,"Eliminar skin","¿Mover a la papelera "+QFileInfo(f).fileName()+"?",QMessageBox::Yes|QMessageBox::No,QMessageBox::No)!=QMessageBox::Yes)return;
   if(!QFile::moveToTrash(f))QMessageBox::warning(this,"Eliminar skin","No se pudo mover la skin a la papelera.");
   refresh(active());
  });
  watch.addPath(dir.absolutePath());
  connect(&watch,&QFileSystemWatcher::directoryChanged,this,[this]{refresh();});
  refresh();
 }
};
static void preferences(){
 ConfigDialog dialog;
 dialog.addPage("Skins modernas",new WalManager,QIcon::fromTheme("preferences-desktop-theme"));
 dialog.exec();
}
static void firstSkin(){
 QDialog dialog;
 dialog.setWindowTitle("Qmmp · Skins modernas");
 dialog.resize(580,450);
 auto layout=new QVBoxLayout(&dialog);layout->addWidget(new WalManager(true));
 dialog.exec();
 if(!skin)qApp->quit();
}
