#include <metal_stdlib>
using namespace metal;

// Positions are in points. Distance fields use the shorter edge for circular shapes in both orientations.
namespace pear {
float hash(float2 p) {
    float3 q = fract(p.xyx * float3(.1031, .1030, .0973));
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}
float noise(float2 p) {
    float2 i = floor(p), f = fract(p);
    f = f*f*(3.-2.*f);
    return mix(mix(hash(i),hash(i+float2(1,0)),f.x),
               mix(hash(i+float2(0,1)),hash(i+1.),f.x), f.y);
}
float cloud(float2 p) {
    float v = 0., a = .55;
    for (int i=0; i<5; ++i) {
        v += noise(p)*a;
        p = float2(1.61*p.x-1.23*p.y,1.23*p.x+1.61*p.y)+8.7;
        a *= .49;
    }
    return v;
}
float spot(float r, float d) { return 1.-smoothstep(r-.002,r+.002,d); }
float glow(float d, float k) { return exp(-abs(d)*k); }
float3 drops(float2 p, float t, float3 col) {
    float2 grid = p*float2(22,4);
    grid.y -= 2.4*t+hash(floor(grid.xx))*17.;
    float2 uv = fract(grid)-.5;
    float h = hash(floor(grid));
    float streak = glow(uv.x+.14*uv.y,32.)*glow(uv.y,5.);
    return col + streak*step(.5,h)*.6;
}
float3 film(int s, float2 uv, float2 p, float2 aspect, float t, float beat, float3 a, float3 b) {
    float r = length(p), angle = atan2(p.y,p.x+.00001);
    float3 dark = float3(.018,.021,.042);
    float3 c = dark;
    if (s==1) { // Storm, backlit cloud banks
        float2 q = p+float2(.03*t,.12);
        float n = cloud(q*3.2+cloud(q*1.6-.06*t));
        float bank = smoothstep(.19,.88,n+.23*r);
        float edge = glow(n+.23*r-.62,18.);
        c = mix(dark+.23*b,a*(.55+.8*beat),bank)+edge*a*.62;
        c *= .25+.95*cloud(q*6.+n);
        float bolt = p.x-.24+.15*noise(float2(p.y*8.,floor(t*4.)))+.035*noise(p*44.);
        c += (glow(bolt,225.)+.26*glow(bolt,16.))*beat*beat*step(uv.y,.64);
    } else if (s==2) { // Tide, lunar reflection broken by the waves
        float horizon = uv.y-.62;
        float2 moon = (uv-float2(.71,.24))*aspect;
        c = mix(.08*b,b*.66+a*.22,smoothstep(.0,.63,uv.y));
        c += float3(1.,.92,.78)*(.35*glow(length(moon),7.)+spot(.071,length(moon)));
        c *= .7+.35*cloud(p*4.+.02*t);
        if (horizon>0.) {
            float wave = noise(float2(p.x*12.,horizon*140.-t*1.4));
            float light = glow(moon.x+.15*(wave-.5),12.)*smoothstep(.42,.85,wave);
            c = b*(.08+.33*wave)+a*light+light*.45;
        }
        float2 boat = (uv-float2(.29+.035*sin(t*.2),.675+.004*sin(t)))*aspect;
        if ((boat.y>0. && boat.y<.021 && abs(boat.x)<.067-boat.y) ||
            (boat.y<0. && boat.y>-.11 && boat.x>0. && boat.x<.065+.57*boat.y)) c=dark;
    } else if (s==3 || s==16) { // Night Drive and Rain
        c += mix(b,a,uv.x)*.13;
        float2 q = p-float2(0,.05);
        float z = abs(q.y)+.018;
        if (s==3 && q.y>0.) {
            float road = abs(q.x)/z;
            c *= .38;
            c += a*glow(road-1.55,17.)*.85;
            c += glow(road-.55,32.)*step(.54,fract(1./z+t*1.9))*.85;
        }
        for (int i=0;i<3;i++) {
            float2 g = p*(5.+float(i)*4.);
            g.x += t*(.14+float(i)*.03);
            float2 id = floor(g);
            float h = hash(id);
            float2 v = fract(g)-.18-.64*float2(h,hash(id+7.));
            float d = length(v);
            float lamp = glow(d,7.)+.6*spot(.075+.09*h,d);
            c += mix(a,float3(.96,.24,.055),h)*lamp*step(.54,h)*smoothstep(.05,.4,abs(q.x)+.4*abs(q.y));
        }
        if (s==16) {
            c = mix(c.bgr,c,.18);
            c += float3(.28,.42,.55)*cloud(p*3.+t*.08);
            c = drops(p*1.7,t*1.32,c);
        }
        c = drops(p,t,c);
    } else if (s==4 || s==11 || s==8) { // Mercury, Liquid and Wet Paint
        float2 q = p*2.7;
        for (int j=1;j<=4;j++) q += .38*sin(q.yx*float(j)+t*.35+float(j));
        float f = sin(q.x+q.y+beat*.4);
        if (s==4) {
            float d = abs(f);
            c = mix(dark, mix(b,float3(.87,.94,1.),d),smoothstep(.35,.91,d));
            c += float3(.9,.95,1.)*glow(d-.74,45.)+a*glow(d-.51,27.);
        } else {
            c = mix(a,b,.5+.5*f)*(.47+.25*cos(q.x*2.));
            if (s==8) c *= .45+cloud(q*2.)+.18*noise(p*450.);
        }
    } else if (s==5) { // Broadcast
        float2 g = (uv-.5)*float2(3.2,4.2)+.5;
        float2 v = abs(fract(g)-.5);
        float h = hash(floor(g)+floor(t*2.));
        float screen = spot(.44,length(max(v-.08,float2(0.)))*.28+.73*max(v.x,v.y));
        float glass = .15+.23*h+.07*noise(p*90.+floor(t*8.));
        float sweep = glow(fract(uv.y*2.-t*.32+h)-.5,12.);
        c = mix(a,b,h)*screen*(glass+.35*sweep)*(.84+.16*cos(p.y*410.));
        c += float3(.8,.33,.09)*glow(v.x-.475,100.)*glow(v.y-.36,64.);
        c += float3(.28,.18,.12)*glow(max(v.x,v.y)-.48,160.);
        c += .5*glow(v.y-.437,120.)*screen;
    } else if (s==6 || s==13) { // Swarm and Warp
        for (int i=1;i<=4;i++) {
            float depth = fract(t*.125+float(i)*.25);
            float2 g = p*(35.-depth*26.);
            if (s==6) g += 1.65*sin(g.yx*.24+t*.62+float(i));
            float2 id = floor(g);
            float2 v = fract(g)-float2(hash(id),hash(id+1.7));
            float d = length(v);
            if (s==13) {
                float2 ray = p/max(r,.001);
                d = length(float2(dot(v,ray)*.17,dot(v,float2(-ray.y,ray.x))));
            }
            float plume = s==6 ? glow(r-.32-.12*sin(angle*3.+t),5.) : smoothstep(.05,.47,r);
            c += mix(a,b,hash(id-3.))*glow(d,12.-beat*3.)*plume*4.*sin(depth*3.14159);
        }
    } else if (s==7 || s==9) { // Xerox and Fly Poster
        float2 q = p+float2(.1*floor(t/4.),0.);
        float torn = noise(q*38.)*.02+noise(q*5.)*.08;
        float sheet = step(.26+torn,abs(p.x+.17*p.y));
        float dots = step(.5,sin(q.x*300.)*sin(q.y*300.));
        float3 ink = s==7 ? float3(.97,.29,.06) : float3(.87,.07,.025);
        c = mix(float3(.91,.88,.79),mix(ink,dark,dots*.75),sheet);
        if (s==9) {
            float2 tile = fract((q+float2(0,torn*.14))*float2(1.7,1.3)+.5)-.5;
            float radius = length((tile+float2(0,.04))*float2(1.,1.4));
            float border = step(.455,max(abs(tile.x),abs(tile.y)));
            c = mix(dark,ink,step(.32,fract(q.y*2.+torn+.22*q.x)));
            c = mix(c,float3(.96,.91,.75),max(border,spot(.29,radius)));
            c *= .90+.10*dots;
            if (abs(tile.y+.37)<.04) c = ink;
        }
        c *= .86+.16*hash(floor(p*650.));
    } else if (s==12) {
        float y = p.y+.21*sin(p.x*3.+t*.21)+.16*noise(float2(p.x*5.,t*.15));
        c += mix(a,b,.5+.5*sin(p.x*4.+t*.2))*glow(y,4.)*(.55+.75*noise(float2(p.x*42.,t*.4)));
    } else if (s==14) {
        float d = r-.34-.022*sin(7.*angle+t)-beat*.035;
        c += mix(a,b,.5+.5*cos(angle+t*.3))*(glow(d,12.)+.9*glow(d,98.));
    } else if (s==15) {
        float y = uv.y-.57;
        float2 q = (uv-float2(.5,.53))*aspect;
        c += mix(a,float3(1.,.16,.09),uv.y)*spot(.23,length(q))*step(.19,fract(uv.y*46.));
        if (y>0.) {
            float2 grid = fract(float2(p.x,.32)/y+float2(0,t*.7));
            c = dark+b*(glow(grid.x-.5,24.)+glow(grid.y-.5,24.))*.65;
        }
    } else {
        float k = abs(fract(angle*1.27324+.5)-.5);
        float f = cloud(float2(k*3.,r*8.-t*.32));
        c = mix(a,b,f)*(.18+.65*pow(abs(sin(f*9.)),4.));
    }
    return c;
}
}

[[ stitchable ]] half4 pearCinema(float2 position, half4 inputColor, float2 size, float time,
                                  float pulse, float scene, half4 first, half4 second) {
    float2 uv = position/max(size,float2(1.));
    float2 aspect = size/max(1.,min(size.x,size.y));
    float2 p = (uv-.5)*aspect;
    float3 col = pear::film(int(scene),uv,p,aspect,time,pulse,float3(first.rgb),float3(second.rgb));
    float grain = pear::hash(floor(position)+floor(time*18.))-.5;
    col *= 1.-.52*smoothstep(.22,.78,length(uv-.5));
    return half4(half3(saturate(col+.042*grain)),1.)*inputColor.a;
}

// A small local displacement keeps the lyric layout intact and lets the active words react to bass.
[[ stitchable ]] float2 pearLetterWave(float2 position, float time, float pulse, float scene) {
    float2 p = position;
    if (scene == 4.) {
        p.y += (1.1 + 4.*pulse)*sin(.075*p.x + 3.2*time);
        p.x += 1.25*cos(.105*p.y + 2.4*time);
    } else if (scene == 8.) {
        p += (1.+2.5*pulse)*sin(p.yx*.039+time*1.55);
    } else if (scene == 5.) {
        p.x += pulse*4.*sin(floor(p.y*.2)+floor(time*15.));
    }
    return p;
}
