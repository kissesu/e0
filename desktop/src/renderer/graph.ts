// 网格、节点和连线都用世界坐标。缩放或平移只改统一变量，坐标不搬回显存。
export interface Camera { x: number; y: number; zoom: number }
export const home: Camera = { x: 0, y: 0, zoom: 1 }

const vertex = '#version 300 es\n' + [
  'layout(location=0) in vec4 ends;',
  'layout(location=1) in vec4 shape;',
  'uniform vec2 screen;',
  'uniform vec3 camera;',
  'out vec2 local;',
  'flat out vec3 style;',
  'void main() {',
  '  vec2 p = vec2(float(gl_VertexID & 1), float(gl_VertexID >> 1)) * 2. - 1.;',
  '  float zoom = camera.z;',
  '  vec2 start = ends.xy * zoom + camera.xy;',
  '  vec2 pixel;',
  '  float size = shape.x * pow(zoom, 0.6);',
  '  if(shape.y == 0.) {',
  '    vec2 delta = (ends.zw - ends.xy) * zoom;',
  '    vec2 normal = vec2(-delta.y, delta.x) / max(length(delta), 0.001);',
  '    local = p * (size + 0.75);',
  '    pixel = start + (p.x * .5 + .5) * delta + normal * local.y;',
  '  } else {',
  '    size = clamp(size, 1., 48.);',
  '    local = p * (size + 6.);',
  '    pixel = start + local;',
  '  }',
  '  style = vec3(size, shape.y, shape.z);',
  '  gl_Position = vec4(pixel / screen * vec2(2., -2.) + vec2(-1., 1.), 0., 1.);',
  '}',
].join('\n')
const fragment = '#version 300 es\n' + [
  'precision highp float;',
  'in vec2 local;',
  'flat in vec3 style;',
  'out vec4 color;',
  'const vec3 ink=vec3(23.,37.,58.)/255.;',
  'const vec3 blue=vec3(35.,90.,233.)/255.;',
  'const vec3 muted=vec3(170.,180.,195.)/255.;',
  'const vec3 line=vec3(154.,166.,184.)/255.;',
  'void main() {',
  '  float radius = style.x;',
  '  if(style.y == 0.) {',
  '    float dist = abs(local.y) - radius;',
  '    vec3 stroke = style.z >= 3. ? blue : style.z == 2. ? vec3(195.,203.,214.)/255. : style.z == 1. ? ink : line;',
  '    float opacity = style.z == 4. ? .18 : style.z == 3. ? 1. : style.z == 1. ? .9 : .85;',
  '    color = vec4(stroke, (1. - smoothstep(-.55,.55,dist)) * opacity);',
  '  } else {',
  '    float d = length(local) - radius;',
  '    bool human = style.y == 3.;',
  '    if(style.y == 2. && d > 2.) {',
  '      color = vec4(ink, 1. - smoothstep(.42, 1.2, abs(d-4.)));',
  '    } else {',
  '      vec3 fill = human ? ink : style.z > 0. ? blue : muted;',
  '      float border = human ? 0. : clamp(radius*.18, .12, 2.);',
  '      color = vec4(mix(fill,vec3(1.),smoothstep(.05,.8,d+border)),1.-smoothstep(-.4,.4,d));',
  '    }',
  '  }',
  '}',
].join('\n')

export function graphRenderer(canvas: HTMLCanvasElement) {
  const gl = canvas.getContext('webgl2', { alpha: true, antialias: false, premultipliedAlpha: false })
  if (!gl) throw new Error('WebGL 2 不可用')
  const program = gl.createProgram()!
  for (const [kind, code] of [[gl.VERTEX_SHADER, vertex], [gl.FRAGMENT_SHADER, fragment]] as const) {
    const shader = gl.createShader(kind)!
    gl.shaderSource(shader, code)
    gl.compileShader(shader)
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
      const reason = gl.getShaderInfoLog(shader)
      gl.deleteShader(shader)
      gl.deleteProgram(program)
      throw new Error(reason || '图谱渲染程序无法编译')
    }
    gl.attachShader(program, shader)
    gl.deleteShader(shader)
  }
  gl.linkProgram(program)
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    gl.deleteProgram(program)
    throw new Error('图谱渲染程序不可用')
  }
  gl.useProgram(program)
  const screen = gl.getUniformLocation(program, 'screen')
  const matrix = gl.getUniformLocation(program, 'camera')
  const buffer = gl.createBuffer()
  gl.bindBuffer(gl.ARRAY_BUFFER, buffer)
  for (const i of [0, 1]) {
    gl.enableVertexAttribArray(i)
    gl.vertexAttribPointer(i, 4, gl.FLOAT, false, 32, i * 16)
    gl.vertexAttribDivisor(i, 1)
  }
  gl.enable(gl.BLEND)
  gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.ONE, gl.ONE_MINUS_SRC_ALPHA)
  let capacity = 0
  let last: Float32Array | undefined
  function upload(next: Float32Array) {
    if (next === last) return
    if (next.length > capacity) {
      capacity = 2 ** Math.ceil(Math.log2(next.length))
      gl!.bufferData(gl!.ARRAY_BUFFER, capacity * 4, gl!.DYNAMIC_DRAW)
      last = undefined
    }
    // 连续变化合并为一次局部上传，窗口只改变视野时不重传数据。
    let from = -1
    for (let i = 0; i <= next.length; i += 8) {
      let changed = false
      if (i < next.length) {
        for (let j = i; j < i + 8; j++) {
          if (last?.[j] !== next[j]) { changed = true; break }
        }
      }
      if (changed && from < 0) from = i
      if (!changed && from >= 0) {
        gl!.bufferSubData(gl!.ARRAY_BUFFER, from * 4, next, from, i - from)
        from = -1
      }
    }
    last = next
  }
  return {
    draw(data: Float32Array, camera: Camera, width: number, height: number) {
      const w = Math.round(width * devicePixelRatio)
      const h = Math.round(height * devicePixelRatio)
      if (canvas.width !== w || canvas.height !== h) {
        canvas.width = w
        canvas.height = h
      }
      gl.viewport(0, 0, w, h)
      gl.clear(gl.COLOR_BUFFER_BIT)
      gl.uniform2f(screen, width, height)
      gl.uniform3f(matrix, camera.x, camera.y, camera.zoom)
      upload(data)
      if (data.length) gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, data.length / 8)
    },
    dispose() {
      gl.deleteBuffer(buffer)
      gl.deleteProgram(program)
    },
  }
}
