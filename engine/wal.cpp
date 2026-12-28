#include <QInputDialog>
#include <QPointer>
#include <QLineEdit>
#include <utility>
#include <qmmpui/playlistmanager.h>
#include <qmmp/qmmp.h>
#include <QCryptographicHash>
#include <QElapsedTimer>
#include <QApplication>
#include <QMenu>
#include <QTimer>
#include <QPainter>
#include <QScreen>
#include <QSettings>
#include <QMessageBox>
#include <QFileDialog>
#include <QMouseEvent>
#include <QImage>
#include <QDebug>
#include <cstdint>
#include <cstring>
#include <qmmp/soundcore.h>
#include <qmmp/trackinfo.h>
#include <qmmp/metadatamanager.h>
#include <qmmp/visual.h>
#include <qmmpui/uifactory.h>
#include <qmmpui/mediaplayer.h>
#include <qmmpui/qmmpuisettings.h>
#include <qmmpui/uihelper.h>
#include <qmmpui/configdialog.h>
#include <qmmpui/filedialog.h>
#include <qmmpui/playlisttrack.h>
extern "C" {
void *walkit_skin_open(const char*,size_t,const char*,const char*,size_t,const char*,size_t,const char*,char**);
void walkit_skin_free(void*);
void wal_select_theme(void*,const char*);
char *wal_changed_theme(void*);
void walkit_string_free(char*);
bool walkit_skin_tick(void*);
int walkit_delay(void*);
void walkit_skin_set_view(void*,int,int);
void paint_all(void*);
bool wal_playlist_window(void*,unsigned);
void wal_sync_rows(void*,const int*,size_t);
void event_in(void*,unsigned,int,int,int,int);
}
static bool live=false;
static QString shot;
static void *skin=nullptr;
static int seq=0;
static QTimer *timer=nullptr;
static QPoint origin;
static int fps=0;
static bool pending=false;
static QElapsedTimer sincePaint;
static void wake(){
 if(timer && timer->isActive() && timer->remainingTime()>1)timer->start(1);
}
static QSettings &settings(){static QSettings prefs("Qmmp","Walkit");return prefs;}
static void choose();
static void preferences();
static void menu();
static void nativeAction(int k,int v);
static bool alwaysOnTop=false;
static PlayListModel* list(){
 auto m=PlayListManager::instance();
 return m?m->selectedPlayList():nullptr;
}
extern "C" const char* caption(int i){
 static QByteArray data;
 data.clear();
 if(live && PlayListManager::instance()){
 auto l=i<0?PlayListManager::instance()->currentPlayList():list();
 if(!l)return data.constData();
 if(i<0)i=l->currentIndex();
 if(i>=0 && i<l->trackCount() && l->track(i))data=l->track(i)->formattedTitle(0).toUtf8();
 }
 return data.constData();
}
// The engine polls AlbumArt while ticking/drawing. Ask Qmmp only on a
// change of the playing source, and keep a bounded ARGB32 snapshot.
static constexpr int maxCoverSide=512;
static QString coverPath;
static QImage coverImage;
static std::uint64_t coverRevision=0;
static void clearCover(){
 if(coverPath.isEmpty()&&coverImage.isNull())return;
 coverPath.clear();
 coverImage=QImage();
 ++coverRevision;
 if(qEnvironmentVariableIsSet("WAL_COVER_AUDIT"))
  qInfo()<<"Walkit cover revision"<<coverRevision<<"cleared";
}
static SoundCore *playingCore(){
 auto *core=live?SoundCore::instance():nullptr;
 if(!core||(core->state()!=Qmmp::Playing&&core->state()!=Qmmp::Paused))return nullptr;
 return core;
}
static QString playingPath(){
 auto *core=playingCore();
 if(!core)return {};
 auto path=core->trackInfo().path();
 return path.isEmpty()?core->path():path;
}
extern "C" const char* wal_track_path(){
 static QByteArray data;
 data=playingPath().toUtf8();
 return data.constData();
}
static void refreshCover(){
 auto path=playingPath();
 if(path.isEmpty()){clearCover();return;}
 if(path==coverPath)return;
 // Missing covers are cached as well, so a skin cannot trigger a repeated
 // media-file or directory lookup while drawing the fallback artwork.
 coverPath=path;
 coverImage=QImage();
 ++coverRevision;
 if(!path.isEmpty()){
  if(auto *manager=MetaDataManager::instance()){
   auto image=manager->getCover(path);
   if(!image.isNull()){
    if(image.width()>maxCoverSide||image.height()>maxCoverSide)
     image=image.scaled(maxCoverSide,maxCoverSide,Qt::KeepAspectRatio,Qt::SmoothTransformation);
    coverImage=image.convertToFormat(QImage::Format_ARGB32);
   }
  }
 }
 if(qEnvironmentVariableIsSet("WAL_COVER_AUDIT"))
  qInfo()<<"Walkit cover revision"<<coverRevision<<coverImage.size();
}
// Called synchronously on the UI thread. Only dimensions and a generation
// cross the boundary every tick; pixels are copied on generation changes.
extern "C" std::uint64_t wal_cover_info(int *w,int *h){
 refreshCover();
 *w=coverImage.width();*h=coverImage.height();
 return coverRevision;
}
extern "C" bool wal_cover_copy(std::uint64_t revision,std::uint32_t *dst,size_t count){
 if(revision!=coverRevision||!dst||coverImage.isNull())return false;
 const auto w=coverImage.width(),h=coverImage.height();
 if(count!=size_t(w)*size_t(h))return false;
 for(int y=0;y<h;++y)
  std::memcpy(dst+size_t(y)*size_t(w),coverImage.constScanLine(y),size_t(w)*sizeof(std::uint32_t));
 return true;
}
extern "C" const char* wal_track_tag(int key){
 static QByteArray data;
 data.clear();
 if(auto *core=playingCore()){
  // Keep the bridge's ordinal mapping separate from Qmmp's enum ABI.
  static constexpr Qmmp::MetaData fields[]={
   Qmmp::TITLE,Qmmp::ARTIST,Qmmp::ALBUMARTIST,Qmmp::ALBUM,Qmmp::COMMENT,
   Qmmp::GENRE,Qmmp::COMPOSER,Qmmp::YEAR,Qmmp::TRACK,Qmmp::DISCNUMBER
  };
  if(key>=0&&key<int(sizeof(fields)/sizeof(fields[0])))
   data=core->metaData(fields[key]).toUtf8();
 }
 return data.constData();
}
#include "meter.h"
static Meter *meter=nullptr;
// Only called synchronously on the Qt thread. Rust copies the snapshot.
extern "C" int audio_frame(int kind,float *dst,int count){
 if(!meter)return 0;
 if(kind!=0){meter->sample();if(!meter->available())return 0;}
 if(kind==0 && count==int(meter->spectrum.size()) && meter->transform()){
  std::copy(meter->spectrum.begin(),meter->spectrum.end(),dst);return count;
 }
 if(kind==1 && count==int(meter->wave.size())){
  std::copy(meter->wave.begin(),meter->wave.end(),dst);return count;
 }
 if(kind==2)return meter->vu[0]|(meter->vu[1]<<8);
 return 0;
}
static void presets(){
 auto *core=SoundCore::instance();
 if(!live||!core)return;
 QSettings file(Qmmp::configDir()+"/eq.preset",QSettings::IniFormat);
 file.sync();
 QMenu menu;
 const auto current=core->eqSettings();
 auto add=[&](QString name,EqSettings eq){
  bool same=current.bands()==eq.bands()&&current.preamp()==eq.preamp();
  for(int i=0;same&&i<eq.bands();++i)same=current.gain(i)==eq.gain(i);
  auto action=menu.addAction(name.replace("&","&&"),[eq]()mutable{
   if(auto c=SoundCore::instance()){
    eq.setEnabled(true);
    c->setEqSettings(eq);
    sincePaint.invalidate();wake();
   }
  });
  action->setCheckable(true);action->setChecked(same);
 };
 // QSettings encodes names containing slashes as nested groups.
 for(const QString &key:file.allKeys()){
  if(!key.endsWith("/Preamp"))continue;
  const QString prefix=key.chopped(6);
  int count=0;
  while(count<31&&file.contains(prefix+"Band"+QString::number(count)))++count;
  if(count!=10&&count!=15&&count!=25&&count!=31)continue;
  EqSettings eq(static_cast<EqSettings::Bands>(count));
  bool valid=true;
  auto read=[&](QString k){
   bool ok=false;
   double value=file.value(k).toDouble(&ok);
   valid=valid&&ok&&std::isfinite(value);
   return qBound(-20.,value,20.);
  };
  eq.setPreamp(read(key));
  for(int i=0;i<count;i++)eq.setGain(i,read(prefix+"Band"+QString::number(i)));
  if(valid)add(prefix.chopped(1),eq);
 }
 if(menu.isEmpty())add("Plano",EqSettings());
 menu.addSeparator();
 auto save=menu.addAction("Guardar ajuste actual…");
 if(menu.exec(QCursor::pos())!=save)return;
 const auto name=QInputDialog::getText(nullptr,"Ecualizador","Nombre del ajuste").trimmed();
 if(name.isEmpty()||name.contains('/')||name.contains(QChar(92)))return;
 if(file.contains(name+"/Preamp")){
  QMessageBox::warning(nullptr,"Ecualizador","Ya existe un ajuste con ese nombre. Elige otro nombre.");
  return;
 }
 file.setValue(name+"/Preamp",current.preamp());
 for(int i=0;i<current.bands();i++)file.setValue(name+"/Band"+QString::number(i),current.gain(i));
 file.sync();
 if(file.status()!=QSettings::NoError)QMessageBox::warning(nullptr,"Ecualizador","No se pudo guardar el ajuste.");
}
extern "C" int qm(int k,int v){
 if(k>=60&&k<=76){if(live&&timer)QTimer::singleShot(0,timer,[k,v]{nativeAction(k,v);});return 0;}
 if(k==33){if(live)QTimer::singleShot(0,presets);return 0;}
 if(k==32){QTimer::singleShot(0,[]{for(auto w:QApplication::topLevelWidgets())if(w->isVisible())w->showMinimized();});return 0;}
 if(k==30){QTimer::singleShot(0,qApp,&QApplication::quit);return 0;}
 if(k==31){QTimer::singleShot(0,menu);return 0;}
 if(!live)return k==0?2:k==27?-1:k==6?180:0;
 auto c=SoundCore::instance();
 auto p=MediaPlayer::instance();
 auto u=QmmpUiSettings::instance();
 if(!c||!p||!u)return 0;
 auto eq=c->eqSettings();
 // Walkit adds 128 to signed MAKI values. Qmmp accepts ±20 dB.
 auto level=[](double d){return qBound(0,qRound(128+d*127/20),255);};
 double gain=qBound(-20.,(v-128)*20./127.,20.);
 switch(k){
 case 80:return u->isRepeatableTrack()?-1:u->isRepeatableList()?1:0;
 case 81:u->setRepeatableTrack(v<0);u->setRepeatableList(v>0);break;
 case 0:return c->state();
 case 1:return c->elapsed();
 case 2:return c->duration();
 case 3:return c->bitrate();
 case 4:return c->audioParameters().sampleRate()/1000;
 case 5:return c->audioParameters().channels();
 case 6:return (qBound(0,c->volume(),100)*255+50)/100;
 case 7:c->setVolume((qBound(0,v,255)*100+127)/255);break;
 case 8:return u->isShuffle();
 case 9:u->setShuffle(v);break;
 case 10:return u->isRepeatableList();
 case 11:u->setRepeatableList(v);break;
 case 12:return eq.isEnabled();
 case 13:eq.setEnabled(v);c->setEqSettings(eq);break;
 case 14:return level(eq.preamp());
 case 15:eq.setPreamp(gain);c->setEqSettings(eq);break;
 case 16:return qRound(qBound(-100,c->balance(),100)*127.0/100);
 case 17:c->setBalance(qRound(qBound(-127,v,127)*100.0/127));break;
 case 18:p->play();break;
 case 19:p->pause();break;
 case 20:p->stop();break;
 case 21:p->next();break;
 case 22:p->previous();break;
 case 23:QTimer::singleShot(0,[]{if(auto u=UiHelper::instance())u->addFiles();});break;
 case 24:c->seek(v);break;
 case 25:return list()?list()->trackCount():0;
 case 26:return list()&&v>=0&&v<list()->trackCount()?list()->track(v)->duration():0;
 case 27:return list()&&list()==PlayListManager::instance()->currentPlayList()?list()->currentIndex():-1;
 case 28:if(auto l=list();l&&v>=0&&v<l->trackCount()){
  p->stop();PlayListManager::instance()->activatePlayList(l);l->setCurrent(v);p->play();
 }break;
 default:if(k>=40&&k<50)return level(eq.gain(k-40));
 if(k>=50&&k<60){eq.setGain(k-50,gain);c->setEqSettings(eq);}
 }
 return 0;
}
static unsigned inputPane=0,playlistPane=0;
extern "C" void playlist_pick(const int *rows,size_t n){
 auto l=live?list():nullptr;
 if(!l)return;
 playlistPane=inputPane;
 QList<PlayListTrack*> selected;
 for(size_t i=0;i<n;i++)if(rows[i]>=0&&rows[i]<l->trackCount())selected.append(l->track(rows[i]));
 l->clearSelection();
 if(!selected.isEmpty())l->setSelected(selected);
}
static bool playlistKey(unsigned id,QKeyEvent *e){
 if(!live||!list()||(!wal_playlist_window(skin,id)&&playlistPane!=id))return false;
 auto l=list();
 auto rows=l->selectedTrackIndexes();
 const int key=e->key();
 if(e->matches(QKeySequence::SelectAll))l->selectAll();
 else if(e->modifiers()!=Qt::NoModifier)return false;
 else if(key==Qt::Key_Delete){
  if(rows.isEmpty()||e->isAutoRepeat())return true;
  const int first=*std::min_element(rows.begin(),rows.end());
  l->removeSelected();
  l->clearSelection();
  if(l->trackCount())l->setSelected(l->track(qMin(first,l->trackCount()-1)));
 }else if(key==Qt::Key_Up||key==Qt::Key_Down||key==Qt::Key_Home||key==Qt::Key_End){
  if(!l->trackCount())return true;
  int row=rows.isEmpty()?0:rows.first()+(key==Qt::Key_Up?-1:1);
  if(key==Qt::Key_Home)row=0;
  if(key==Qt::Key_End)row=l->trackCount()-1;
  l->clearSelection();
  l->setSelected(l->track(qBound(0,row,l->trackCount()-1)));
 }else if(key==Qt::Key_Return||key==Qt::Key_Enter){
  if(!rows.isEmpty()&&!e->isAutoRepeat())qm(28,rows.first());
  return true;
 }else return false;
 rows=l->selectedTrackIndexes();
 wal_sync_rows(skin,rows.constData(),rows.size());
 if(!rows.isEmpty())event_in(skin,id,9,0,0,rows.first());
 sincePaint.invalidate();wake();return true;
}
class Pane:public QWidget{
public:
 unsigned id;
 QImage frame;
 int wheelRemainder=0;
 Pane(unsigned i):QWidget(nullptr,Qt::Window|Qt::FramelessWindowHint),id(i){
 setAttribute(Qt::WA_TranslucentBackground);
 if(alwaysOnTop)setWindowFlag(Qt::WindowStaysOnTopHint);
 setAttribute(Qt::WA_ShowWithoutActivating,!shot.isEmpty());
 setWindowTitle("Qmmp · Walkit");
 setMouseTracking(true);
 }
 void changeEvent(QEvent *e)override{
  QWidget::changeEvent(e);
  if(e->type()==QEvent::WindowStateChange&&!isMinimized()){
   pending=true;sincePaint.invalidate();wake();
  }
 }
 void paintEvent(QPaintEvent*)override{QPainter(this).drawImage(0,0,frame);}
 void input(int k,QMouseEvent*e){auto pt=e->pos();inputPane=id;
 if(k==0)event_in(skin,id,8,e->modifiers().testFlag(Qt::ControlModifier),e->modifiers().testFlag(Qt::ShiftModifier),0);
 event_in(skin,id,k,pt.x(),pt.y(),seq);sincePaint.invalidate();wake();}
 void mousePressEvent(QMouseEvent*e)override{if(e->button()==Qt::LeftButton){++seq;input(0,e);}}
 void mouseMoveEvent(QMouseEvent*e)override{input(e->buttons()&Qt::LeftButton?1:3,e);}
 void mouseReleaseEvent(QMouseEvent*e)override{if(e->button()==Qt::LeftButton)input(2,e);}
 void mouseDoubleClickEvent(QMouseEvent*e)override{input(5,e);}
 void wheelEvent(QWheelEvent *e)override{
  if(e->phase()==Qt::ScrollBegin)wheelRemainder=0;
  const int delta=e->angleDelta().y();
  if(delta)wheelRemainder+=delta*QApplication::wheelScrollLines();
  else if(e->pixelDelta().y())wheelRemainder+=qRound(120.0*e->pixelDelta().y()/qMax(1,fontMetrics().height()));
  const int rows=-wheelRemainder/120;
  wheelRemainder%=120;
  if(rows){
   const QPoint pt=e->position().toPoint();
   event_in(skin,id,10,pt.x(),pt.y(),rows);
   sincePaint.invalidate();wake();
  }
  e->accept();
 }
 void leaveEvent(QEvent*)override{wheelRemainder=0;event_in(skin,id,4,0,0,seq);wake();}
 void contextMenuEvent(QContextMenuEvent*)override{
  if(live&&wal_playlist_window(skin,id))QTimer::singleShot(0,[]{nativeAction(76,0);});
  else QTimer::singleShot(0,menu);
 }
 void keyPressEvent(QKeyEvent*e)override{
 if(live&&e->key()==Qt::Key_J&&e->modifiers()==Qt::NoModifier){
  if(!e->isAutoRepeat()&&UiHelper::instance()&&list())UiHelper::instance()->jumpToTrack(this,list());
  return;
 }
 if(live&&e->key()==Qt::Key_P&&e->modifiers()==Qt::ControlModifier){QTimer::singleShot(0,preferences);return;}
 if(playlistKey(id,e))return;
 if(e->matches(QKeySequence::Open))QTimer::singleShot(0,choose);
 else if(e->key()==Qt::Key_Space)qm(qm(0,0)==2?18:19,0);
 else if(e->key()==Qt::Key_Escape)menu();
 }
 void closeEvent(QCloseEvent*)override{event_in(skin,id,7,0,0,0);wake();}
};
static QMap<unsigned,Pane*> panes;
static QSet<unsigned> seen;
static void syncSelection(){
 if(skin&&list()){
  const auto rows=list()->selectedTrackIndexes();
  wal_sync_rows(skin,rows.constData(),rows.size());
 }
 pending=true;sincePaint.invalidate();wake();
}
static void setTopmost(bool on){
 alwaysOnTop=on;
 settings().setValue("alwaysOnTop",on);
 for(auto p:panes){
  const auto state=p->windowState();
  const bool visible=p->isVisible();
  p->setWindowFlag(Qt::WindowStaysOnTopHint,on);
  if(visible){p->setWindowState(state);p->show();}
 }
}
static void fillPlayback(QMenu &m){
 auto c=SoundCore::instance();
 auto u=QmmpUiSettings::instance();
 auto p=MediaPlayer::instance();
 if(!c||!u||!p)return;
 auto check=[&](QString label,bool checked,auto callback){
  auto a=m.addAction(label);
  a->setCheckable(true);a->setChecked(checked);
  QObject::connect(a,&QAction::triggered,&m,callback);
 };
 m.addAction(QObject::tr("Play / Pause"),[]{nativeAction(67,0);});
 m.addAction(QObject::tr("Stop"),[]{qm(20,0);});
 m.addAction(QObject::tr("Previous"),[]{qm(22,0);});
 m.addAction(QObject::tr("Next"),[]{qm(21,0);});
 m.addSeparator();
 m.addAction(QObject::tr("Jump to track…"),[]{nativeAction(71,0);});
 m.addAction(QObject::tr("Track information…"),[]{nativeAction(65,0);});
 m.addSeparator();
 check(QObject::tr("Shuffle"),u->isShuffle(),[u](bool on){u->setShuffle(on);});
 check(QObject::tr("Repeat playlist"),u->isRepeatableList(),[u](bool on){u->setRepeatableList(on);});
 check(QObject::tr("Repeat track"),u->isRepeatableTrack(),[u](bool on){u->setRepeatableTrack(on);});
 check(QObject::tr("No playlist advance"),u->isNoPlayListAdvance(),[u](bool on){u->setNoPlayListAdvance(on);});
 check(QObject::tr("Playlist transition"),u->isPlayListTransitionEnabled(),[u](bool on){u->setPlayListTransitionEnabled(on);});
 check(QObject::tr("Mute"),c->isMuted(),[c](bool on){c->setMuted(on);});
 check(QObject::tr("Always on top"),alwaysOnTop,[](bool on){setTopmost(on);});
}
// These are user-facing Qmmp operations, not skin-local simulations. Removal
// operates on playlist entries only, never on the music files themselves.
static void nativeAction(int k,int v){
 if(!live||!skin)return;
 auto manager=PlayListManager::instance();
 auto helper=UiHelper::instance();
 auto core=SoundCore::instance();
 auto player=MediaPlayer::instance();
 if(!manager||!helper||!core||!player)return;
 auto model=list();
 auto parent=qApp->activeWindow();
 switch(k){
 case 65:
  if(auto playing=manager->currentPlayList())playing->showDetailsForCurrent(parent);
  return;
 case 66:core->setMuted(!core->isMuted());wake();return;
 case 67:if(core->state()==Qmmp::Playing)player->pause();else player->play();wake();return;
 case 68:setTopmost(!alwaysOnTop);return;
 case 69:helper->about(parent);return;
 case 70:
  if(core->duration()>0)core->seek(qBound<qint64>(0,core->elapsed()+v,core->duration()));
  wake();return;
 case 71:if(model)helper->jumpToTrack(parent,model);return;
 case 72:preferences();return;
 case 74:if(model)helper->addDirectory(parent,model);return;
 case 75:if(model)helper->addUrl(parent,model);return;
 default:break;
 }
 if(!model)return;
 // A popup is deferred from Rust, and MAKI keeps ticking during exec().
 // Suppress duplicate native menus while one is already open.
 static bool menuOpen=false;
 if(menuOpen)return;
 menuOpen=true;
 QMenu m;
 auto item=[&](const char *label,auto callback){
  return m.addAction(QObject::tr(label),callback);
 };
 // Use the manager's selected playlist, just like the classic interface.
 if(k==60){
  item("Add files…",[helper]{helper->addFiles();});
  item("Add directory…",[helper]{helper->addDirectory();});
  item("Add URL…",[helper]{helper->addUrl();});
 }else if(k==61){
  item("Remove selected",[manager]{manager->removeSelected();});
  item("Remove all",[manager]{manager->clear();});
  item("Remove unselected",[manager]{manager->removeUnselected();});
  m.addSeparator();
  item("Remove unavailable",[manager]{manager->removeInvalidTracks();});
  item("Remove duplicates",[manager]{manager->removeDuplicates();});
  item("Refresh metadata",[manager]{manager->refresh();});
 }else if(k==62){
  item("Select all",[manager]{manager->selectAll();});
  item("Select none",[manager]{manager->clearSelection();});
  item("Invert selection",[manager]{manager->invertSelection();});
 }else if(k==63){
  item("Track information…",[manager]{manager->showDetails();});
  item("Add selected to queue",[manager]{manager->addToQueue();});
  item("Clear queue",[manager]{manager->clearQueue();});
  item("Stop after selected",[manager]{manager->stopAfterSelected();});
  m.addSeparator();
  for(bool selected:{false,true}){
   auto sort=m.addMenu(selected?QObject::tr("Sort selection"):QObject::tr("Sort playlist"));
   for(auto entry: {std::pair<const char*,PlayListModel::SortMode>{"Title",PlayListModel::TITLE},
          {"Artist",PlayListModel::ARTIST},{"Album",PlayListModel::ALBUM},
          {"Track number",PlayListModel::TRACK},{"Filename",PlayListModel::FILENAME}}){
    sort->addAction(QObject::tr(entry.first),[manager,selected,mode=entry.second]{
     if(selected)manager->sortSelection(mode);else manager->sort(mode);
    });
   }
  }
  item("Reverse list",[manager]{manager->reverseList();});
  item("Randomize list",[manager]{manager->randomizeList();});
 }else if(k==64){
  item("New playlist",[manager]{if(auto l=manager->createPlayList())manager->selectPlayList(l);});
  item("Rename playlist…",[manager]{
   QPointer<PlayListModel> l=manager->selectedPlayList();
   if(!l)return;
   bool ok=false;
   auto name=QInputDialog::getText(qApp->activeWindow(),QObject::tr("Playlist"),
     QObject::tr("Name"),QLineEdit::Normal,l->name(),&ok).trimmed();
   if(ok&&l&&!name.isEmpty())l->setName(name);
  });
  item("Close playlist…",[manager]{
   QPointer<PlayListModel> l=manager->selectedPlayList();
   if(l&&QMessageBox::question(qApp->activeWindow(),QObject::tr("Playlist"),
      QObject::tr("Close this playlist?"))==QMessageBox::Yes&&l)manager->removePlayList(l);
  });
  m.addSeparator();
  item("Load playlist…",[helper]{helper->loadPlayList();});
  item("Save playlist…",[helper]{helper->savePlayList();});
  m.addSeparator();
  item("Previous playlist",[manager]{manager->selectPreviousPlayList();});
  item("Next playlist",[manager]{manager->selectNextPlayList();});
  auto select=m.addMenu(QObject::tr("Select playlist"));
  for(auto l:manager->playLists()){
   auto a=select->addAction(l->name().replace("&","&&"),[manager,l=QPointer<PlayListModel>(l)]{
    if(l)manager->selectPlayList(l);
   });
   a->setCheckable(true);a->setChecked(l==model);
  }
 }else if(k==76){
  item("Track information…",[manager]{manager->showDetails();});
  item("Remove selected",[manager]{manager->removeSelected();});
  item("Add selected to queue",[manager]{manager->addToQueue();});
  item("Stop after selected",[manager]{manager->stopAfterSelected();});
 }else if(k==73)fillPlayback(m);
 if(!m.isEmpty())m.exec(QCursor::pos());
 menuOpen=false;
 syncSelection();
}

extern "C" void place(unsigned id,int x,int y,int w,int h,bool fallback){
 seen.insert(id);
 auto &p=panes[id];
 if(!p){
  p=new Pane(id);
  if(fallback){
   p->setWindowFlags(Qt::Window|Qt::WindowTitleHint|Qt::WindowCloseButtonHint);
   if(alwaysOnTop)p->setWindowFlag(Qt::WindowStaysOnTopHint);
   p->setAttribute(Qt::WA_TranslucentBackground,false);
   p->setWindowTitle("Qmmp · Lista de reproducción");
   p->setFixedSize(w,h);
  }
 }
 const QRect rect(origin+QPoint(x,y),QSize(w,h));
 if(p->geometry()!=rect)p->setGeometry(rect);
 if(!p->isVisible())p->show();
}
extern "C" uint *surface_pixels(unsigned id,int w,int h){
 auto *p=panes.value(id);
 if(!p)return nullptr;
 if(p->frame.size()!=QSize(w,h))
    p->frame=QImage(w,h,QImage::Format_ARGB32_Premultiplied);
 if(p->frame.isNull()||p->frame.bytesPerLine()!=4*w)return nullptr;
 return reinterpret_cast<uint*>(p->frame.bits());
}
extern "C" void present(unsigned id,int x,int y,int w,int h){
 if(auto *p=panes.value(id))p->update(QRect(x,y,w,h));
}
static QString themeKey;
static void saveTheme(){
 if(!live||!skin||themeKey.isEmpty())return;
 if(auto raw=wal_changed_theme(skin)){
  const auto name=QString::fromUtf8(raw);
  walkit_string_free(raw);
  if(settings().value(themeKey).toString()!=name){
   settings().setValue(themeKey,name);
   settings().sync();
  }
  if(qEnvironmentVariableIsSet("WAL_VERIFY_FRAMES"))qInfo()<<"WAL theme"<<name;
 }
}
static int frames=0;
static void tick(){
 if(!skin)return;
 // Walkit checks its 25 ms visual clock inside tick(). Publish before
 // that check so scripts and every draw call see the same audio snapshot.
 if(meter)meter->beginTick();
 pending=walkit_skin_tick(skin)||pending||panes.isEmpty();
 saveTheme();
 const int period=fps>0?(1000+fps-1)/fps:0;
 // Keep MAKI and the player clock running. Leave the last damage pending
 // until a pane returns, without scheduling a one-millisecond retry loop.
 const bool suspended=live&&!panes.isEmpty()&&std::all_of(panes.cbegin(),panes.cend(),
    [](const Pane *p){return p->isMinimized();});
 if(!suspended&&pending&&(!period||!sincePaint.isValid()||sincePaint.elapsed()>=period)){
 pending=false;
 sincePaint.start();
 seen.clear();
 paint_all(skin);
 for(auto id:panes.keys())if(!seen.contains(id))delete panes.take(id);
 }
 // Rendering can be capped, but the clock driving MAKI is independent.
 if(live && !qEnvironmentVariableIsSet("WAL_TEST")){
  int delay=walkit_delay(skin);
  if(!suspended&&pending)delay=qMin(delay,qMax(1,period-int(sincePaint.elapsed())));
  if(timer->interval()!=delay)timer->setInterval(delay);
 }
 if(qEnvironmentVariableIsSet("WAL_TEST")){
  ++frames;
  if(frames==10 || frames==20 || frames==30 || frames==40 || frames==50 || frames==60){
   Pane *pl=nullptr;
   for(auto p:panes)if(p->isVisible()&&wal_playlist_window(skin,p->id))pl=p;
   if(frames==10){
    if(pl)pl->close();
   }else{
    bool expected=frames==30||frames==50;
    if(bool(pl)!=expected||(pl&&pl->frame.isNull())){
     qWarning()<<"Playlist state mismatch at frame"<<frames;
     qApp->exit(4);return;
    }
    if(pl)qInfo()<<"Playlist pane"<<pl->id<<pl->frame.size()<<pl->windowTitle();
    if(frames==60){
     qInfo()<<"Walkit test windows"<<panes.size()<<"playlist cycle OK";
     qApp->exit(0);return;
    }
    if(frames==50)pl->close();
    else event_in(skin,0,frames==40?6:11,0,0,0);
   }
   sincePaint.invalidate();pending=true;
  }
 }
 if(!shot.isEmpty())for(auto p:panes)p->update();
 if(!shot.isEmpty()&&++frames==120){
 QRect box;
 for(auto p:panes)box|=p->geometry();
 if(box.isEmpty()||box.width()>8192||box.height()>8192){qApp->exit(2);return;}
 QImage im(box.size(),QImage::Format_ARGB32_Premultiplied);im.fill(Qt::transparent);
 QPainter painter(&im);
 for(auto p:panes)painter.drawImage(p->pos()-box.topLeft(),p->frame);
 painter.end();qApp->exit(im.save(shot)?0:3);
 }
}
static QByteArray readFile(QString name){
 if(name.isEmpty())return {}; QFile f(name);
 if(f.size()>128*1024*1024||!f.open(QIODevice::ReadOnly))return {};
 return f.readAll();
}
static QDir collectionDir(){
 return QDir(QDir(Qmmp::configDir()).absoluteFilePath("skins/modern"));
}
// Preserve each distinct archive, including downloads that share a filename.
// QFile::copy fails on a concurrent collision and never overwrites a skin.
static QString collectWal(const QString &source){
 const QFileInfo src(source);
 auto dir=collectionDir();
 if(!src.isFile()||!dir.mkpath("."))return {};
 if(!src.isSymLink()&&src.absolutePath()==dir.absolutePath())return src.absoluteFilePath();
 QByteArray original;
 for(const auto &entry:dir.entryInfoList(QDir::Files|QDir::NoSymLinks)){
  if(entry.size()!=src.size()||entry.suffix().compare("wal",Qt::CaseInsensitive)!=0)continue;
  if(original.isEmpty())original=readFile(source);
  if(!original.isEmpty()&&readFile(entry.absoluteFilePath())==original)return entry.absoluteFilePath();
 }
 auto dest=dir.absoluteFilePath(src.fileName());
 for(int i=2;QFileInfo::exists(dest)||QFileInfo(dest).isSymLink();++i)
  dest=dir.absoluteFilePath(src.completeBaseName()+" ("+QString::number(i)+").wal");
 return QFile::copy(source,dest)?dest:QString();
}
static bool loadWal(QString file){
 if(!file.endsWith(".wal",Qt::CaseInsensitive))return false;
 auto bytes=readFile(file),base=readFile(settings().value("wasabi").toString());
 char *error=nullptr;
 auto next=walkit_skin_open(bytes.data(),bytes.size(),file.toUtf8(),nullptr,0,base.isEmpty()?nullptr:base.data(),base.size(),"/usr/share/fonts/truetype/liberation",&error);
 if(!next){
 QString msg=QString::fromUtf8(error);walkit_string_free(error);
 if(shot.isEmpty())QMessageBox::warning(nullptr,"Walkit",msg);else qWarning()<<msg;
 return false;
 }
 saveTheme();
 // Window ids are local to a skin. A new id can require different decorations.
 qDeleteAll(panes);panes.clear();
 walkit_skin_free(skin);skin=next;playlistPane=inputPane=0;
 if(live){
  themeKey="themes/"+QString::fromLatin1(QCryptographicHash::hash(bytes,QCryptographicHash::Sha256).toHex());
  auto saved=settings().value(themeKey).toString();
  if(!saved.isEmpty())wal_select_theme(skin,saved.toUtf8());
 }
 sincePaint.invalidate();pending=true;
 auto area=qApp->primaryScreen()->availableGeometry();
 origin=area.topLeft()+QPoint(50,50);
 walkit_skin_set_view(skin,area.width()-50,area.height()-50);
 if(live){
  const auto copy=collectWal(file);
  if(copy.isEmpty())QMessageBox::warning(nullptr,"Colección de skins","La skin está en uso, pero no se pudo guardar una copia en la colección.");
  settings().setValue("wal",copy.isEmpty()?file:copy);
  settings().sync();
 }
 tick();return true;
}
// Use the file-dialog plugin selected in Qmmp preferences. Standalone previews
// have no Qmmp UI session and keep their ordinary Qt file picker.
static QString walkitOpenFile(QWidget *parent,const QString &caption,const QString &dir,const QString &filter){
 return live?FileDialog::getOpenFileName(parent,caption,dir,filter)
            :QFileDialog::getOpenFileName(parent,caption,dir,filter);
}
static QStringList walkitOpenFiles(QWidget *parent,const QString &caption,const QString &dir,const QString &filter){
 return live?FileDialog::getOpenFileNames(parent,caption,dir,filter)
            :QFileDialog::getOpenFileNames(parent,caption,dir,filter);
}
#include "manager.h"
static void choose(){
 auto path=walkitOpenFile(nullptr,"Elegir skin moderna",QDir::homePath(),"Winamp Modern (*.wal *.WAL)");
 if(!path.isEmpty())loadWal(path);
 if(!skin)qApp->quit();
}
static void menu(){
 QMenu m;
 m.addAction("Abrir skin WAL…",choose);
 m.addAction("Lista de reproducción",[]{event_in(skin,0,6,0,0,0);sincePaint.invalidate();wake();});
 if(live){
 m.addAction("Ajustes del ecualizador…",[]{QTimer::singleShot(0,presets);});
 auto rates=m.addMenu("Frecuencia de dibujo");
 for(int rate:{0,60,40,30,20,15}){
  QString label=rate?QString("%1 fps").arg(rate):QString("Automática");
  if(rate==20)label+=" · Bajo consumo";
  auto a=rates->addAction(label,[rate]{fps=rate;settings().setValue("fps",rate);sincePaint.invalidate();wake();});
  a->setCheckable(true);a->setChecked(fps==rate);
 }
 m.addAction("Añadir música…",[]{QTimer::singleShot(0,[]{nativeAction(60,0);});});
 auto controls=m.addMenu(QObject::tr("Playback"));
 fillPlayback(*controls);
 auto playlist=m.addMenu(QObject::tr("Playlist"));
 for(auto entry: {std::pair<const char*,int>{"Add",60},{"Remove",61},{"Select",62},{"Miscellaneous",63},{"Playlists",64}})
  playlist->addAction(QObject::tr(entry.first),[k=entry.second]{QTimer::singleShot(0,[k]{nativeAction(k,0);});});
 m.addAction("Preferencias de Qmmp…",preferences);
 m.addAction("Base Wasabi…",[]{
 auto path=walkitOpenFile(nullptr,"Base Wasabi",{},"ZIP (*.zip)");
 if(!path.isEmpty()){settings().setValue("wasabi",path);loadWal(settings().value("wal").toString());}
 });
 }
 m.addAction("Salir",qApp,&QApplication::quit);
 m.exec(QCursor::pos());
}
class Session:public QObject{
public:
 Session(){
 qApp->setQuitOnLastWindowClosed(false);
 timer=new QTimer(this);
 connect(timer,&QTimer::timeout,this,tick);
 // MMD3 volumebasstreble 0x1f4 and playertools 0x62 use 10 ms.
 timer->setTimerType(Qt::PreciseTimer);
 timer->start(10);
 if(live)QTimer::singleShot(0,this,[]{
 if(!MediaPlayer::instance()||!SoundCore::instance()||!UiHelper::instance())qWarning()<<"Qmmp services unavailable";
 fps=qBound(0,settings().value("fps",0).toInt(),100);
 alwaysOnTop=settings().value("alwaysOnTop",false).toBool();
 auto core=SoundCore::instance();
 if(core){
  connect(core,&SoundCore::stateChanged,timer,[]{sincePaint.invalidate();wake();});
  connect(core,&SoundCore::volumeChanged,timer,[]{wake();});
  connect(core,&SoundCore::trackInfoChanged,timer,[]{wake();});
  connect(core,&SoundCore::eqSettingsChanged,timer,[]{wake();});
  connect(core,&SoundCore::mutedChanged,timer,[]{wake();});
 }
 if(auto manager=PlayListManager::instance()){
  connect(manager,&PlayListManager::selectedPlayListChanged,timer,[]{if(timer)QTimer::singleShot(0,timer,syncSelection);});
 }
 meter=new Meter;
 if(qEnvironmentVariableIsSet("WAL_AUDIO_AUDIT")){
  QTimer::singleShot(8000,qApp,&QApplication::quit);
 }
 auto file=qEnvironmentVariable("QMMP_WAL",settings().value("wal").toString());
 if(file.isEmpty()||!QFileInfo::exists(file)||!loadWal(file))firstSkin();
 });
 }
 ~Session(){saveTheme();timer->stop();timer=nullptr;delete meter;meter=nullptr;qDeleteAll(panes);panes.clear();walkit_skin_free(skin);skin=nullptr;clearCover();}
};
class Factory:public QObject,public UiFactory{
 Q_OBJECT
 Q_PLUGIN_METADATA(IID "UiFactory/1.0")
 Q_INTERFACES(UiFactory)
public:
 UiProperties properties()const override{return {"Walkit · Winamp Modern (.wal)","walkit",false};}
 QObject *create()override{live=true;return new Session;}
 void showAbout(QWidget*)override{}
 QString translation()const override{return {};}
};
extern "C" int preview(int n,char **args){
 QApplication a(n,args);
 Session session;
 QString path;
 for(int i=1;i<n;++i){
 if(QString(args[i])=="--screenshot"&&i+1<n)shot=args[++i];
 else path=args[i];
 }
 if(path.isEmpty())return 1;
 if(!QFile::exists(path)&&shot.isEmpty())QTimer::singleShot(0,choose);
 else if(!loadWal(path))return 1;
 return a.exec();
}
#include "wal.moc"

extern "C" QMenu *popup_new(QMenu *parent,const char*title){
 return parent?parent->addMenu(QString::fromUtf8(title)):new QMenu;
}
extern "C" void popup_item(QMenu*m,const char*text,int id,bool checked,bool disabled){
 if(!text){m->addSeparator();return;}
 auto a=m->addAction(QString::fromUtf8(text));
 a->setData(id);a->setCheckable(checked);a->setChecked(checked);a->setEnabled(!disabled);
}
extern "C" int popup_run(QMenu *m){
 timer->stop();
 auto a=m->exec(QCursor::pos());
 int result=a?a->data().toInt():0;
 delete m;
 timer->start();
 return result;
}
