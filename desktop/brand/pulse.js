// 直接沿用脉冲原稿的几何生成、着色器、投影和放电时序。独立于业务图，不读取任务数据。
;(() => {
  'use strict'
  function grow(key) {
    let seed = key | 0
    const rand = () => (seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) / 4294967296
    const between = (a, b) => a + (b - a) * rand(),
      noise = () => (rand() + rand() + rand() - 1.5) * 1.7
    const mix = (a, b, t) => a.map((x, i) => x + (b[i] - x) * t)
    const jitter = (a, r, z = r) => [a[0] + noise() * r, a[1] + noise() * r, a[2] + noise() * z]
    const gap = (a, b) => Math.hypot(...a.map((v, k) => v - b[k]))
    const paths = [],
      points = [],
      hubs = []
    const green = [0.19, 1, 0.79],
      mint = [0.42, 1, 0.88],
      ice = [0.22, 0.68, 1],
      blue = [0.24, 0.46, 0.98],
      violet = [0.58, 0.44, 0.99]
    const tone = () => [green, mint, ice, blue, violet][Math.floor(rand() * 5)]
    const origin = [0, -24, 0]
    // 数组打包为 4 组属性，代表空间、法向、光谱、传播时序
    const push = (a, v, n, o, color, birth, phase, spike, weight) =>
      a.push(...v, o, ...n, ...color, birth, phase, spike, weight)
    const spot = (x, r, s, col, d, p, dt, role = 0) => push(points, x, [0, 0, r], s, col, d, p, dt, role)
    function wire(vertices, w, op, color, birth, end, phase, target, event, role, fade = false) {
      const dist = [0]
      for (let i = 1; i < vertices.length; i++)
        dist.push(dist[i - 1] + gap(vertices[i - 1], vertices[i]))
      const len = dist.at(-1) || 1
      const begin = paths.length
      for (let i = 0; i < vertices.length; i++) {
        const v = vertices[i],
          a = vertices[Math.max(0, i - 1)],
          b = vertices[Math.min(i + 1, vertices.length - 1)]
        const t = dist[i] / len,
          l = Math.hypot(b[0] - a[0], b[1] - a[1]) || 1
        const angle = [(a[1] - b[1]) / l, (b[0] - a[0]) / l]
        const tip = Math.pow(Math.abs(t * 2 - 1), 9)
        let thickness = w * (1 + 0.17 * Math.sin(13 * t + event) + tip * 1.4),
          energy = op * (1 + 0.27 * tip)
        if (fade) {
          energy *= 1 - t * t
          thickness *= 1 - 0.6 * t
        }
        for (const sign of [-1, 1])
          push(
            paths,
            v,
            [...angle, thickness * sign],
            energy,
            color,
            birth + (end - birth) * t,
            phase + (target - phase) * t,
            event + t * 0.22,
            role,
          )
      }
      // 退化三角形隔开相邻曲线
      const stride = 14
      if (begin) {
        const first = paths.slice(begin, begin + stride)
        paths.splice(begin, 0, ...paths.slice(begin - stride, begin), ...first)
      }
    }
    function smooth(knots, steps = 6) {
      const out = []
      for (let i = 0; i < knots.length - 1; i++) {
        const p = knots[i - 1] || knots[i],
          q = knots[i],
          r = knots[i + 1],
          s = knots[i + 2] || r
        for (let j = 0; j < steps; j++) {
          const t = j / steps,
            h = t * t,
            k = h * t
          out.push(
            q.map(
              (x, c) =>
                x +
                0.5 *
                  ((r[c] - p[c]) * t +
                    (2 * p[c] - 5 * x + 4 * r[c] - s[c]) * h +
                    (3 * x - p[c] - 3 * r[c] + s[c]) * k),
            ),
          )
        }
      }
      out.push(knots.at(-1))
      return out
    }
    function hub(x, y, z, col, phase, role, r = 2.1, fuzz = 10) {
      const v = jitter([x, y, z], fuzz, fuzz * 2.8),
        d = gap(v, origin) / 200 + 0.05 + rand() * 0.26
      const obj = { v, col, phase, d, r: r * between(0.78, 1.26), role }
      hubs.push(obj)
      return obj
    }
    function link(A, B, role = 0, bend = 0, count = 3) {
      if (!role && A.d > B.d) [A, B] = [B, A]
      const a = A.v,
        b = B.v,
        L = gap(a, b)
      const sweep = jitter(mix(a, b, 0.51), L * 0.068)
      sweep[1] += bend
      const trail = between(0, 4),
        hue = mix(A.col, B.col, 0.45),
        core = role > 0
      const d0 = A.d,
        d1 = B.d
      for (let i = 0; i < count; i++) {
        const primary = i === 0
        const drift = primary ? 2 : between(0.046, 0.128) * Math.min(L, 155)
        const k = jitter(sweep, drift, drift * 2)
        const b1 = jitter(mix(a, k, 0.51), 0.066 * L)
        const b2 = jitter(mix(b, k, 0.56), 0.064 * L)
        const path = smooth([a, b1, k, b2, b], primary ? 9 : 6)
        const phase = core ? A.phase : 0,
          delay = primary ? 0 : noise() * 0.16
        const lum = (primary ? 0.35 : between(0.084, 0.24)) * (core ? 0.73 : role < 0 ? 0.56 : 0.82)
        const factor = core ? (primary ? 1 : between(0.22, 0.9)) : 0
        const col = mix(hue, tone(), between(0, 0.5))
        wire(
          path,
          primary ? 0.67 : between(0.27, 0.54),
          lum,
          col,
          d0 + delay,
          d1 + delay,
          phase + delay,
          (core ? B.phase : 0) + delay,
          trail + i * 0.051,
          factor,
        )
        if (primary || rand() < 0.55) {
          const idx = Math.floor(between(4, path.length - 4)),
            t = idx / (path.length - 1)
          spot(
            path[idx],
            between(0.42, 1.33),
            between(0.4, 0.92),
            col,
            d0 + (d1 - d0) * t + delay,
            phase + (core ? B.phase - phase : 0) * t + delay,
            trail + t * 0.22,
            factor,
          )
          if (rand() < 0.68)
            twig(path[idx], path[idx - 3], col, between(18, 60), d0 + (d1 - d0) * t, 1, 0.65)
        }
      }
    }
    function twig(p, from, col, L, d, level, strength) {
      const angle = Math.atan2(p[1] - from[1], p[0] - from[0]) + noise() * 0.73
      const end = [p[0] + L * Math.cos(angle), p[1] + L * Math.sin(angle), p[2] + L * noise() * 0.4]
      const mid = jitter(mix(p, end, 0.58), L * 0.115)
      const q = smooth([p, jitter(mix(p, mid, 0.5), 0.07 * L), mid, end], 5)
      const delay = L / 135
      wire(
        q,
        between(0.28, 0.84),
        between(0.14, 0.3) * strength,
        col,
        d,
        d + delay,
        0,
        0,
        rand() * 5,
        0,
        true,
      )
      if (rand() < 0.6)
        spot(q[11], between(0.4, 1.15), 0.57 * strength, col, d + delay * 0.7, 0, rand() * 4, 0)
      if (level > 0) {
        const n = rand() < 0.42 ? 2 : 1
        for (let i = 0; i < n; i++)
          twig(mid, p, col, L * between(0.38, 0.76), d + delay * 0.55, level - 1, strength * 0.84)
      }
    }
    // 只有一小部分连接参与同步放电。两个运动方向各自从内侧起步。
    const left = [
      [-65, -39, 10, 0],
      [-121, -100, 47, 0.39],
      [-210, -114, 0, 0.76],
      [-294, -66, -24, 1.14],
      [-312, 32, 14, 1.52],
      [-268, 108, 28, 1.84],
      [-184, 148, 2, 2.16],
      [-91, 106, 6, 2.57],
    ]
    const right = [
      [59, -40, 8, 0],
      [92, -134, 28, 0.38],
      [172, -191, 42, 0.8],
      [259, -153, -5, 1.16],
      [301, -39, -24, 1.58],
      [278, 86, 28, 2.02],
      [194, 157, 47, 2.4],
      [99, 119, 19, 2.71],
      [59, 50, 16, 3.03],
    ]
    const series = (arr) =>
      arr.map(([x, y, z, phase], i) =>
        hub(x, y, z, mix(green, ice, rand() * 0.62), phase, 1, i % 2 ? 2.05 : 2.6, 9),
      )
    const e = series(left),
      zero = series(right)
    for (const group of [e, zero])
      for (let i = 1; i < group.length; i++) link(group[i - 1], group[i], 1, noise() * 9, 7)
    const mid = hub(-186, 5, 0, mint, 2.05, 1, 1.36, 5)
    link(e[4], mid, 1, 4, 6)
    link(mid, { ...e[0], phase: 2.7 }, 1, 5, 6)
    link(zero.at(-1), { ...zero[0], phase: 3.38 }, 1, 0, 6)
    const heart = hub(0, -24, 0, ice, 0, 0, 2.3, 0)
    heart.d = 0
    link(heart, e[0], 0, -6, 4)
    link(heart, zero[0], 0, -8, 4)
    const keys = hubs.slice()
    // 外围支路在每次重新生长时独立取样，深度控制虚实
    for (const [x, y] of [
      [-411, -53],
      [-272, -202],
      [-432, 107],
      [-249, 207],
      [-13, 110],
      [17, -119],
      [354, 52],
      [380, -153],
      [452, 34],
      [264, 209],
      [134, -20],
      [34, 213],
      [-137, -207],
      [163, -240],
    ]) {
      const u = hub(x, y, between(-106, 62), tone(), 0, 0, between(1.2, 2.1), 24)
      const near = keys.slice().sort((a, b) => gap(a.v, u.v) - gap(b.v, u.v))
      for (let i = 0; i < 3; i++) link(u, near[i], 0, noise() * 23, i === 0 ? 4 : 2)
    }
    const outside = hubs.slice(keys.length)
    for (const u of outside) {
      const a = outside.filter((v) => u !== v).sort((a, b) => gap(a.v, u.v) - gap(b.v, u.v))
      if (gap(a[0].v, u.v) < 275) link(u, a[0], -1, noise() * 24, 2)
    }
    for (let i = 0; i < 39; i++) {
      const a = rand() * Math.PI * 2,
        r = Math.sqrt(rand()) * 0.99
      const u = hub(
        476 * r * Math.cos(a),
        257 * r * Math.sin(a),
        between(-205, -80),
        tone(),
        0,
        -1,
        between(0.45, 1.42),
        18,
      )
      const an = hubs.slice(0, -1).sort((a, b) => gap(a.v, u.v) - gap(b.v, u.v))
      for (let j = 0; j < 3; j++) link(u, an[j], -1, noise() * 15, 1)
    }
    for (let i = 0; i < hubs.length; i++) {
      const u = hubs[i],
        v = u.v,
        now = rand() * 4
      const strength = u.role < 0 ? 0.58 : u.role === 0 ? 0.95 : 0.85
      spot(v, u.r, strength, u.col, u.d, u.phase, now, Math.max(u.role, 0))
      const n = u.role < 0 ? 5 : Math.floor(between(12, 21))
      for (let j = 0; j < n; j++) {
        const a = rand() * 2 * Math.PI,
          from = [v[0] + Math.cos(a), v[1] + Math.sin(a), v[2]]
        const l = between(25, 113) * (i >= keys.length && u.role === 0 ? 1.37 : 1)
        twig(v, from, mix(u.col, tone(), rand() * 0.32), l, u.d, 2, strength)
        if (j % 2 === 0)
          spot(
            jitter(v, between(8, 45)),
            between(0.26, 0.82),
            rand() * 0.75,
            u.col,
            u.d + rand() * 0.5,
            0,
            now,
            0,
          )
      }
    }
    return [new Float32Array(paths), new Float32Array(points)]
  }

  function scene(canvas, gl) {
    const vert = `#version 300 es
 precision highp float;
 layout(location=0) in vec4 a;
 layout(location=1) in vec3 n;
 layout(location=2) in vec3 hue;
 layout(location=3) in vec4 timing;
 uniform vec2 res,turn;
 uniform vec3 touch;
 uniform float time,beat;
 uniform bool dots;
 out vec3 light;
 out float edge;
 out float energy;
 float sq(float x){return x*x;}
 mat2 spin(float x){return mat2(cos(x),sin(x),-sin(x),cos(x));}
 void main(){
  vec3 v=a.xyz;
  float t=time;
  v.xy+=vec2(3.8*sin(t*.62+v.y*.017+v.z*.005),4.5*sin(t*.47+v.x*.014+v.z*.011));
  v.xz=spin(.086*sin(t*.48)+turn.x)*v.xz;
  v.yz=spin(.066*cos(t*.45)+turn.y)*v.yz;
  float lens=1540./(1540.-v.z);
  float scale=min(res.x/1536.,res.y/900.);
  vec2 xy=v.xy*lens;
  float wait=t-timing.x;
  float wave=exp(-sq((distance(xy,touch.xy)-touch.z*290.)/37.))*exp(-touch.z*1.65);
  float flash=mod(t*.55-timing.z+2.5,5.)-2.5;
  float spark=exp(-sq(flash/.023));
  float lag=beat-timing.y;
  float trace=smoothstep(-.22,.08,lag)*exp(-max(lag,0.)*.68);
  float front=exp(-sq(lag/.089));
  float pulse=timing.w*(1.22*trace+3.4*front+1.32*exp(-sq((beat-3.06)/.93)));
  float gain=1.+pulse+wave*3.+spark*1.68+.53*exp(-sq((wait-.25)/.19));
  float depth=smoothstep(-275.,-16.,v.z)*.76+.24;
  float shimmer=.90+.11*sin(a.x*.028+a.y*.018+t*1.81+timing.z);
  energy=(dots?(n.z>1.46?.59:.41):.76)*a.w*gain*depth*shimmer*smoothstep(-.16,.38,wait);
  light=mix(hue,vec3(.18,1.,.84),min(.54,pulse*.22));
  float r=abs(n.z)*lens*scale;
  vec2 pos=xy*scale;
  if(dots){
   float radius=max(.55,r*(1.+.06*pulse+.14*wave));
   gl_PointSize=max(4.,radius*(n.z>1.46?43.:15.));
   edge=.5*gl_PointSize/radius;
   energy*=min(1.,r/.55);
  }else{
   float width=max(1.12,1.76*r);
   edge=sign(n.z);
   pos+=n.xy*width*edge;
   energy*=r/width*1.84;
   gl_PointSize=1.;
  }
  gl_Position=vec4(pos*vec2(2.,-2.)/res,0.,1.);
 }`
    const frag = `#version 300 es
 precision highp float;
 in vec3 light;
 in float energy,edge;
 uniform bool dots;
 out vec4 color;
 void main(){
  vec3 c;
  if(dots){
   float d=length(gl_PointCoord*2.-1.)*edge;
   float core=exp(-d*d*1.36);
   c=1.76*core*mix(light,vec3(1.),.67)+light*(.46*exp(-.52*d)+.059*exp(-d*d*.012));
  }else{
   float k=1.-abs(edge);
   c=light*(k*k*.62+k*.38);
  }
  color=vec4(c*energy,1.);
 }`
    const screen = `#version 300 es
 out vec2 uv;
 void main(){
  uv=vec2((gl_VertexID<<1)&2,gl_VertexID&2);
  gl_Position=vec4(2.*uv-1.,0.,1.);
 }`
    const glow = `#version 300 es
 precision highp float;
 in vec2 uv;
 uniform sampler2D src;
 uniform vec2 stepSize;
 out vec4 color;
 void main(){
  vec3 c=vec3(0.);
  for(int i=-5;i<=5;i++){
   float x=float(i);
   c+=texture(src,uv+x*stepSize).rgb*exp(-.125*x*x)*.20056;
  }
  color=vec4(c,1.);
 }`
    const finish = `#version 300 es
 precision highp float;
 in vec2 uv;
 uniform sampler2D src,soft;
 out vec4 color;
 void main(){
  vec3 base=texture(src,uv).rgb;
  vec3 blur=texture(soft,uv).rgb;
  color=vec4(base+blur*.52,1.);
 }`
    function program(v, f) {
      const p = gl.createProgram()
      for (const [type, src] of [
        [gl.VERTEX_SHADER, v],
        [gl.FRAGMENT_SHADER, f],
      ]) {
        const s = gl.createShader(type)
        gl.shaderSource(s, src)
        gl.compileShader(s)
        if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw Error(gl.getShaderInfoLog(s))
        gl.attachShader(p, s)
        gl.deleteShader(s)
      }
      gl.linkProgram(p)
      if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw Error(gl.getProgramInfoLog(p))
      const u = {}
      for (let i = 0; i < gl.getProgramParameter(p, gl.ACTIVE_UNIFORMS); i++) {
        const name = gl.getActiveUniform(p, i).name
        u[name] = gl.getUniformLocation(p, name)
      }
      return { p, u }
    }
    const scene = program(vert, frag),
      blur = program(screen, glow),
      out = program(screen, finish)
    const layers = [0, 1].map(() => {
      const vao = gl.createVertexArray(),
        buf = gl.createBuffer()
      gl.bindVertexArray(vao)
      gl.bindBuffer(gl.ARRAY_BUFFER, buf)
      ;[4, 3, 3, 4].forEach((len, i) => {
        gl.enableVertexAttribArray(i)
        gl.vertexAttribPointer(i, len, gl.FLOAT, false, 56, [0, 16, 28, 40][i])
      })
      gl.bindVertexArray(null)
      return { vao, buf }
    })
    const targets = [0, 1, 2].map(() => {
      const tex = gl.createTexture(),
        fb = gl.createFramebuffer()
      gl.bindTexture(gl.TEXTURE_2D, tex)
      for (let dir of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T])
        gl.texParameteri(gl.TEXTURE_2D, dir, gl.CLAMP_TO_EDGE)
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR)
      gl.bindFramebuffer(gl.FRAMEBUFFER, fb)
      gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, tex, 0)
      return { tex, fb }
    })
    const [base, half, soft] = targets
    let sx, sy, w, h
    function resize() {
      const d = Math.min(devicePixelRatio, 2, 1600 / canvas.clientWidth, 1000 / canvas.clientHeight)
      w = canvas.width = Math.max(1, Math.round(canvas.clientWidth * d))
      h = canvas.height = Math.max(1, Math.round(canvas.clientHeight * d))
      sx = Math.ceil(w / 2)
      sy = Math.ceil(h / 2)
      targets.forEach(({ tex, fb }, i) => {
        gl.bindTexture(gl.TEXTURE_2D, tex)
        gl.texImage2D(
          gl.TEXTURE_2D,
          0,
          gl.RGBA8,
          i ? sx : w,
          i ? sy : h,
          0,
          gl.RGBA,
          gl.UNSIGNED_BYTE,
          null,
        )
        gl.bindFramebuffer(gl.FRAMEBUFFER, fb)
        if (gl.checkFramebufferStatus(gl.FRAMEBUFFER) !== gl.FRAMEBUFFER_COMPLETE)
          throw Error('画布初始化失败')
      })
    }
    function upload(seed) {
      grow(seed).forEach((verts, i) => {
        gl.bindBuffer(gl.ARRAY_BUFFER, layers[i].buf)
        gl.bufferData(gl.ARRAY_BUFFER, verts, gl.STATIC_DRAW)
        layers[i].count = verts.length / 14
      })
    }
    function pass(fb, tex) {
      gl.bindFramebuffer(gl.FRAMEBUFFER, fb)
      gl.bindTexture(gl.TEXTURE_2D, tex)
      gl.drawArrays(gl.TRIANGLES, 0, 3)
    }
    let time = 0.38,
      press = -30,
      x = 0,
      y = 0,
      rx = 0,
      ry = 0
    const start = 3.82
    function draw() {
      gl.viewport(0, 0, w, h)
      gl.bindFramebuffer(gl.FRAMEBUFFER, base.fb)
      gl.clear(gl.COLOR_BUFFER_BIT)
      gl.enable(gl.BLEND)
      gl.blendFunc(gl.ONE, gl.ONE)
      const { p, u } = scene
      gl.useProgram(p)
      gl.uniform2f(u.res, w, h)
      gl.uniform2f(u.turn, rx, ry)
      gl.uniform3f(u.touch, x, y, time - press)
      gl.uniform1f(u.time, time)
      gl.uniform1f(u.beat, (time - start) % 11.6)
      layers.forEach(({ vao, count }, i) => {
        gl.bindVertexArray(vao)
        gl.uniform1i(u.dots, i)
        gl.drawArrays(i ? gl.POINTS : gl.TRIANGLE_STRIP, 0, count)
      })
      gl.bindVertexArray(null)
      gl.disable(gl.BLEND)
      gl.viewport(0, 0, sx, sy)
      gl.useProgram(blur.p)
      gl.uniform2f(blur.u.stepSize, 1 / sx, 0)
      pass(half.fb, base.tex)
      gl.uniform2f(blur.u.stepSize, 0, 1 / sy)
      pass(soft.fb, half.tex)
      gl.viewport(0, 0, w, h)
      gl.useProgram(out.p)
      gl.uniform1i(out.u.soft, 1)
      gl.activeTexture(gl.TEXTURE1)
      gl.bindTexture(gl.TEXTURE_2D, soft.tex)
      gl.activeTexture(gl.TEXTURE0)
      pass(null, base.tex)
    }

    upload(crypto.getRandomValues(new Uint32Array(1))[0])
    return {
      resize,
      paint(delta, px, py) {
        time += delta
        rx += (px - rx) * (1 - Math.exp(-delta * 4.8))
        ry += (py - ry) * (1 - Math.exp(-delta * 4.8))
        draw()
      },
      pulse(px, py) {
        const size = Math.min(w / 1536, h / 900)
        x = (px * w) / size
        y = (py * h) / size
        press = time
      },
    }
  }
  const welcome = document.getElementById('welcome')
  const art = document.getElementById('pulseArt')
  const canvas = document.getElementById('pulse')
  const reduced = matchMedia('(prefers-reduced-motion: reduce)')
  let animation,
    frame = 0,
    last = 0,
    px = 0,
    py = 0,
    unavailable = false
  function tick(stamp) {
    if (!last || stamp - last >= 31) {
      animation.paint(last ? Math.min(0.12, (stamp - last) / 1000) : 0, px, py)
      last = stamp
    }
    frame = requestAnimationFrame(tick)
  }
  function sync() {
    cancelAnimationFrame(frame)
    last = 0
    if (welcome.hidden || document.hidden || reduced.matches || unavailable) {
      canvas.hidden = true
      return
    }
    try {
      if (!animation) {
        const gl = canvas.getContext('webgl2', {
          alpha: false,
          depth: false,
          antialias: false,
          powerPreference: 'low-power',
        })
        if (!gl) {
          unavailable = true
          return
        }
        animation = scene(canvas, gl)
      }
      canvas.hidden = false
      animation.resize()
      frame = requestAnimationFrame(tick)
    } catch {
      unavailable = true
      canvas.hidden = true
    }
  }
  new ResizeObserver(sync).observe(art)
  new MutationObserver(sync).observe(welcome, { attributes: true, attributeFilter: ['hidden'] })
  document.addEventListener('visibilitychange', sync)
  reduced.addEventListener('change', sync)
  canvas.addEventListener('webglcontextlost', (e) => {
    e.preventDefault()
    unavailable = true
    sync()
  })
  canvas.addEventListener('webglcontextrestored', () => {
    unavailable = false
    animation = null
    sync()
  })
  welcome.addEventListener('pointermove', (e) => {
    px = (0.5 - e.clientX / innerWidth) * 0.42
    py = (0.5 - e.clientY / innerHeight) * 0.32
  })
  welcome.addEventListener('pointerdown', (e) => {
    if (!animation || canvas.hidden) return
    const r = canvas.getBoundingClientRect()
    const u = (e.clientX - r.x) / r.width,
      v = (e.clientY - r.y) / r.height
    if (u >= 0 && u <= 1 && v >= 0 && v <= 1) animation.pulse(u - 0.5, v - 0.5)
  })
})()
