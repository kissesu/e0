// 远景群方块使用世界坐标。缩放或平移只改统一变量，坐标不搬回显存。
export interface Camera { x: number; y: number; zoom: number }
export const home: Camera = { x: 0, y: 0, zoom: 1 }

const vertex = `#version 300 es
layout(location=0) in vec4 box;
layout(location=1) in vec4 tint;
uniform vec2 screen;
uniform vec3 camera;
out vec2 local;
flat out vec4 color;
flat out float radius;
void main() {
  vec2 side=vec2(float(gl_VertexID & 1),float(gl_VertexID >> 1))*2.-1.;
  radius=box.z*camera.z;
  local=side*(radius+1.);
  vec2 pixel=box.xy*camera.z+camera.xy+local;
  gl_Position=vec4(pixel/screen*vec2(2.,-2.)+vec2(-1.,1.),0.,1.);
  color=tint;
}`
const fragment = `#version 300 es
precision highp float;
in vec2 local;
flat in vec4 color;
flat in float radius;
out vec4 ink;
void main() {
  float r=radius*.52;
  vec2 d=abs(local)-vec2(radius-r);
  float edge=length(max(d,0.))+min(max(d.x,d.y),0.)-r;
  ink=vec4(color.rgb,color.a*(1.-smoothstep(-.5,.5,edge)));
}`

export function graphRenderer(canvas: HTMLCanvasElement) {
  const gl = canvas.getContext('webgl2', { alpha: true, antialias: false, premultipliedAlpha: true })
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
