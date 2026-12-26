precision highp float;

uniform vec4 clear_color;

layout(location = 0) out vec4 written;

void main() {
  written = clear_color;
}
