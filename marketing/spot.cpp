#include <cairo.h>
#include <cmath>
#include <algorithm>
#include <cstdio>
using namespace std;
cairo_t*c;
double ease(double t){t=clamp(t,0.,1.);return t*t*(3-2*t);}
void ink(int v,double a=1){cairo_set_source_rgba(c,(v>>16)/255.,(v>>8&255)/255.,(v&255)/255.,a);}
int paper=0xfff3e4,orange=0xff7946,dark=0x171310;
void label(const char*s,double x,double y,double size,int col,double t,bool center=false,bool bold=true){
cairo_select_font_face(c,"Adwaita Sans",CAIRO_FONT_SLANT_NORMAL,bold?CAIRO_FONT_WEIGHT_BOLD:CAIRO_FONT_WEIGHT_NORMAL);
cairo_set_font_size(c,size);cairo_text_extents_t e;cairo_text_extents(c,s,&e);
double a=ease(t*3);ink(col,a);cairo_move_to(c,x-(center?e.x_advance/2:0),y+32*(1-a));cairo_show_text(c,s);}
void pic(cairo_surface_t*p,double x,double y,double w,double h,double zoom,double ox=0,double oy=0){
cairo_save(c);cairo_new_path(c);for(int i=0;i<4;i++)cairo_arc(c,x+(i==0||i==3?w-20:20),y+(i<2?h-20:20),20,i*M_PI_2,(i+1)*M_PI_2);
cairo_clip(c);cairo_translate(c,x,y);cairo_scale(c,zoom,zoom);cairo_set_source_surface(c,p,-ox,-oy);cairo_pattern_set_filter(cairo_get_source(c),CAIRO_FILTER_GOOD);cairo_paint(c);cairo_restore(c);}
int main(int argc,char **argv){
auto ui=cairo_image_surface_create_from_png("docs/hush.png"),logo=cairo_image_surface_create_from_png(argv[1]);
auto s=cairo_image_surface_create(CAIRO_FORMAT_RGB24,1920,1080);c=cairo_create(s);
cairo_set_line_cap(c,CAIRO_LINE_CAP_ROUND);
for(int f=0;f<600;f++){
double t=f/30.;ink(dark);cairo_paint(c);
if(t<5||t>=15){
bool end=t>=15;double u=end?t-15:t-2.5;
cairo_new_path(c);for(int j=0;j<21;j++){
ink(orange,.19+.021*j);cairo_set_line_width(c,2);
for(int x=-5;x<1930;x+=5){
double v=x-960,amp=1-ease((t-1.6)/.9);
double y=(end?920:810)+j*5+(60+amp*135)*sin(x*.005-t*2+j*.11)*cos(x*.002+2*t+j*.04);
cairo_line_to(c,x,y);}cairo_stroke(c);}
if(u<0){label("Less noise.",960,435,165,paper,t+.15,true);}
else{
double z=180*ease(u*4);
if(z>0)pic(logo,728-z/2,360-z/2,z,z,z/500);
label("Hush",857,418,162,paper,u);
label("A quiet Spotify player.",960,555,65,paper,u-.19,true,false);
if(end){
label("Windows   /   macOS   /   Linux   /   Android",960,645,38,paper,u-.36,true,false);
label("Get Hush at github.com/nonvegan/hush",960,763,52,orange,u-.55,true);
label("Requires Spotify Premium and your own Spotify developer app.",960,830,30,paper,u-.75,true,false);}
}}
else if(t<10){
double u=t-5;
label("Your music",102,400,104,paper,u);
label("comes first.",102,515,104,orange,u-.12);
label("Pin your favorites to Home.",106,632,46,paper,u-.37,false,false);
label("Skip the recommendations.",106,699,46,paper,u-.58,false,false);
pic(ui,840+1080*(1-ease(u*2)),85,1140,910,.74,0,45+270*ease((u-1)/4));
}else{
double u=t-10;
ink(0xb7410e);cairo_paint(c);
pic(ui,125,80+1020*(1-ease(u*2)),552,920,.575,1600);
label("Take control.",810,370,108,paper,u);
label("Play on your phone,",816,496,60,paper,u-.26,false,false);
label("speakers or computer.",816,573,60,paper,u-.43,false,false);
label("All from Hush.",816,719,64,paper,u-1.4);
}
cairo_surface_flush(s);fwrite(cairo_image_surface_get_data(s),4,1920*1080,stdout);
}}
