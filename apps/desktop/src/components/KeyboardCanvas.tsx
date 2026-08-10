import {
  useEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type PointerEvent,
} from "react";
import { F75_BOUNDS, F75_GEOMETRY } from "../data/f75Geometry";
import type { LightingEffect } from "../types";

type KeyboardCanvasProps = {
  color: string;
  brightness: number;
  live: boolean;
  effect: LightingEffect;
  speed: number;
  perKeyColors: Record<number, string>;
  onPaintKey?: (ledIndex: number) => void;
};

function parseHex(color: string) {
  return {
    red: Number.parseInt(color.slice(1, 3), 16),
    green: Number.parseInt(color.slice(3, 5), 16),
    blue: Number.parseInt(color.slice(5, 7), 16),
  };
}

export function KeyboardCanvas({
  color,
  brightness,
  live,
  effect,
  speed,
  perKeyColors,
  onPaintKey,
}: KeyboardCanvasProps) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const lastPaintedRef = useRef<number | null>(null);
  const [activeLedIndex, setActiveLedIndex] = useState(
    F75_GEOMETRY[0].ledIndex,
  );

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;

    const context = canvas.getContext("2d");
    if (!context) return;

    let animationFrame = 0;
    let lastFrame = Number.NEGATIVE_INFINITY;

    const draw = (timestamp: number) => {
      const bounds = canvas.getBoundingClientRect();
      const pixelRatio = Math.min(window.devicePixelRatio || 1, 2);
      const surfaceWidth = Math.max(1, Math.floor(bounds.width * pixelRatio));
      const surfaceHeight = Math.max(1, Math.floor(bounds.height * pixelRatio));
      if (canvas.width !== surfaceWidth || canvas.height !== surfaceHeight) {
        canvas.width = surfaceWidth;
        canvas.height = surfaceHeight;
      }
      context.setTransform(pixelRatio, 0, 0, pixelRatio, 0, 0);
      context.clearRect(0, 0, bounds.width, bounds.height);

      const padding = 16;
      const scale = Math.min(
        (bounds.width - padding * 2) / F75_BOUNDS.width,
        (bounds.height - padding * 2) / F75_BOUNDS.height,
      );
      const offsetX = (bounds.width - F75_BOUNDS.width * scale) / 2;
      const offsetY = (bounds.height - F75_BOUNDS.height * scale) / 2;
      const rgb = parseHex(color);
      const seconds = timestamp / 1000;

      const effectIntensity = (ledIndex: number) => {
        if (effect === "breathe") {
          const cycle = seconds * speed * Math.PI * 2 / 2.8;
          return 0.14 + 0.86 * (Math.sin(cycle - Math.PI / 2) + 1) / 2;
        }
        if (effect === "wave") {
          const column = Math.floor(ledIndex / 6);
          const position = column / 14 * Math.PI * 2;
          const travel = seconds * speed * Math.PI * 2 / 2.2;
          return 0.1 + 0.9 * (Math.sin(position - travel) + 1) / 2;
        }
        return 1;
      };

      const lightingFor = (ledIndex: number) => {
        const keyRgb =
          effect === "perKey"
            ? parseHex(perKeyColors[ledIndex] ?? "#000000")
            : rgb;
        const intensity = brightness / 100 * effectIntensity(ledIndex);
        const red = Math.round(keyRgb.red * intensity);
        const green = Math.round(keyRgb.green * intensity);
        const blue = Math.round(keyRgb.blue * intensity);
        return {
          led: `rgba(${red}, ${green}, ${blue}, 0.92)`,
          glow: `rgba(${red}, ${green}, ${blue}, ${live ? 0.4 : 0.26})`,
        };
      };

      context.save();
      context.translate(offsetX, offsetY);
      context.scale(scale, scale);

      context.shadowColor = "rgba(0, 0, 0, 0.58)";
      context.shadowBlur = 28;
      context.shadowOffsetY = 13;
      const bodyGradient = context.createLinearGradient(0, 0, 0, F75_BOUNDS.height);
      bodyGradient.addColorStop(0, "#22262d");
      bodyGradient.addColorStop(0.48, "#16191f");
      bodyGradient.addColorStop(1, "#101217");
      context.fillStyle = bodyGradient;
      context.beginPath();
      context.roundRect(8, 8, 644, 274, 18);
      context.fill();

      context.shadowColor = "transparent";
      context.strokeStyle = "rgba(255, 255, 255, 0.08)";
      context.lineWidth = 1;
      context.beginPath();
      context.roundRect(8.5, 8.5, 643, 273, 17.5);
      context.stroke();

      for (const key of F75_GEOMETRY) {
        const lighting = lightingFor(key.ledIndex);
        if (key.kind === "knob") {
          const centerX = key.x + key.width / 2;
          const centerY = key.y + key.height / 2;
          context.shadowColor = lighting.glow;
          context.shadowBlur = 18;
          context.fillStyle = lighting.led;
          context.beginPath();
          context.arc(centerX, centerY, key.width / 2 + 2, 0, Math.PI * 2);
          context.fill();
          context.shadowColor = "rgba(0, 0, 0, 0.6)";
          context.shadowBlur = 8;
          const knobGradient = context.createRadialGradient(
            centerX - 5,
            centerY - 7,
            2,
            centerX,
            centerY,
            key.width / 2,
          );
          knobGradient.addColorStop(0, "#4a5059");
          knobGradient.addColorStop(0.5, "#252a31");
          knobGradient.addColorStop(1, "#111318");
          context.fillStyle = knobGradient;
          context.beginPath();
          context.arc(centerX, centerY, key.width / 2 - 2, 0, Math.PI * 2);
          context.fill();
          context.strokeStyle = "rgba(255,255,255,0.14)";
          context.lineWidth = 1;
          context.stroke();
          if (effect === "perKey" && key.ledIndex === activeLedIndex) {
            context.strokeStyle = "#ff8a64";
            context.lineWidth = 2;
            context.beginPath();
            context.arc(centerX, centerY, key.width / 2 + 4, 0, Math.PI * 2);
            context.stroke();
          }
          continue;
        }

        context.shadowColor = lighting.glow;
        context.shadowBlur = live ? 10 : 7;
        context.fillStyle = lighting.led;
        context.beginPath();
        context.roundRect(key.x - 1.5, key.y - 1.5, key.width + 3, key.height + 3, 5);
        context.fill();

        context.shadowColor = "rgba(0, 0, 0, 0.45)";
        context.shadowBlur = 4;
        context.shadowOffsetY = 2;
        const capGradient = context.createLinearGradient(
          key.x,
          key.y,
          key.x,
          key.y + key.height,
        );
        capGradient.addColorStop(0, "#343941");
        capGradient.addColorStop(1, "#20242a");
        context.fillStyle = capGradient;
        context.beginPath();
        context.roundRect(key.x, key.y, key.width, key.height, 4);
        context.fill();

        context.shadowColor = "transparent";
        context.strokeStyle = "rgba(255, 255, 255, 0.11)";
        context.lineWidth = 0.7;
        context.stroke();

        context.fillStyle = "rgba(241, 244, 248, 0.78)";
        const fontSize = key.label.length > 4 ? 6.2 : key.label.length > 2 ? 7 : 8.5;
        context.font = `500 ${fontSize}px "Segoe UI", sans-serif`;
        context.textAlign = "center";
        context.textBaseline = "middle";
        context.fillText(
          key.label,
          key.x + key.width / 2,
          key.y + key.height / 2 + 0.4,
        );

        if (effect === "perKey" && key.ledIndex === activeLedIndex) {
          context.strokeStyle = "#ff8a64";
          context.lineWidth = 2;
          context.beginPath();
          context.roundRect(
            key.x - 2,
            key.y - 2,
            key.width + 4,
            key.height + 4,
            6,
          );
          context.stroke();
        }
      }

      context.restore();
    };

    const render = (timestamp: number) => {
      if (timestamp - lastFrame >= 1000 / 30) {
        draw(timestamp);
        lastFrame = timestamp;
      }
      animationFrame = window.requestAnimationFrame(render);
    };

    const redraw = () => draw(window.performance.now());
    const observer = new ResizeObserver(redraw);
    observer.observe(canvas);
    redraw();
    if (effect !== "solid") {
      animationFrame = window.requestAnimationFrame(render);
    }

    return () => {
      observer.disconnect();
      window.cancelAnimationFrame(animationFrame);
    };
  }, [activeLedIndex, brightness, color, effect, live, perKeyColors, speed]);

  const keyAtPointer = (event: PointerEvent<HTMLCanvasElement>) => {
    const canvas = canvasRef.current;
    if (!canvas) return undefined;

    const bounds = canvas.getBoundingClientRect();
    const padding = 16;
    const scale = Math.min(
      (bounds.width - padding * 2) / F75_BOUNDS.width,
      (bounds.height - padding * 2) / F75_BOUNDS.height,
    );
    const offsetX = (bounds.width - F75_BOUNDS.width * scale) / 2;
    const offsetY = (bounds.height - F75_BOUNDS.height * scale) / 2;
    const x = (event.clientX - bounds.left - offsetX) / scale;
    const y = (event.clientY - bounds.top - offsetY) / scale;

    return F75_GEOMETRY.find((key) => {
      if (key.kind === "knob") {
        const centerX = key.x + key.width / 2;
        const centerY = key.y + key.height / 2;
        return Math.hypot(x - centerX, y - centerY) <= key.width / 2 + 4;
      }
      return (
        x >= key.x - 3 &&
        x <= key.x + key.width + 3 &&
        y >= key.y - 3 &&
        y <= key.y + key.height + 3
      );
    });
  };

  const paintPointer = (event: PointerEvent<HTMLCanvasElement>) => {
    if (!onPaintKey) return;
    const key = keyAtPointer(event);
    if (!key || lastPaintedRef.current === key.ledIndex) return;
    lastPaintedRef.current = key.ledIndex;
    setActiveLedIndex(key.ledIndex);
    onPaintKey(key.ledIndex);
  };

  const moveActiveKey = (
    direction: "left" | "right" | "up" | "down",
  ) => {
    const current =
      F75_GEOMETRY.find((key) => key.ledIndex === activeLedIndex) ??
      F75_GEOMETRY[0];
    const centerX = current.x + current.width / 2;
    const centerY = current.y + current.height / 2;
    const candidates = F75_GEOMETRY.filter((key) => {
      const x = key.x + key.width / 2;
      const y = key.y + key.height / 2;
      if (direction === "left") return x < centerX - 2;
      if (direction === "right") return x > centerX + 2;
      if (direction === "up") return y < centerY - 2;
      return y > centerY + 2;
    });

    const nearest = candidates.sort((left, right) => {
      const score = (key: (typeof F75_GEOMETRY)[number]) => {
        const x = key.x + key.width / 2;
        const y = key.y + key.height / 2;
        const primary =
          direction === "left" || direction === "right"
            ? Math.abs(x - centerX)
            : Math.abs(y - centerY);
        const cross =
          direction === "left" || direction === "right"
            ? Math.abs(y - centerY)
            : Math.abs(x - centerX);
        return primary + cross * 3;
      };
      return score(left) - score(right);
    })[0];

    if (nearest) setActiveLedIndex(nearest.ledIndex);
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLCanvasElement>) => {
    if (!onPaintKey) return;
    const directions = {
      ArrowLeft: "left",
      ArrowRight: "right",
      ArrowUp: "up",
      ArrowDown: "down",
    } as const;
    const direction = directions[event.key as keyof typeof directions];
    if (direction) {
      event.preventDefault();
      moveActiveKey(direction);
      return;
    }
    if (event.key === " " || event.key === "Enter") {
      event.preventDefault();
      onPaintKey(activeLedIndex);
    }
  };
  const activeKeyLabel =
    F75_GEOMETRY.find((key) => key.ledIndex === activeLedIndex)?.label ?? "Esc";

  return (
    <canvas
      ref={canvasRef}
      className={`keyboard-canvas ${onPaintKey ? "editable" : ""}`}
      tabIndex={onPaintKey ? 0 : -1}
      onKeyDown={handleKeyDown}
      onPointerDown={(event) => {
        if (!onPaintKey) return;
        event.currentTarget.focus();
        event.currentTarget.setPointerCapture(event.pointerId);
        lastPaintedRef.current = null;
        paintPointer(event);
      }}
      onPointerMove={(event) => {
        if (event.buttons === 1) paintPointer(event);
      }}
      onPointerUp={(event) => {
        lastPaintedRef.current = null;
        if (event.currentTarget.hasPointerCapture(event.pointerId)) {
          event.currentTarget.releasePointerCapture(event.pointerId);
        }
      }}
      aria-keyshortcuts="ArrowUp ArrowDown ArrowLeft ArrowRight Space Enter"
      aria-label={
        onPaintKey
          ? `AULA F75 per-key painter. Active key ${activeKeyLabel}. Use arrow keys to move and Space to paint.`
          : `AULA F75 ${effect} lighting preview in ${color} at ${brightness}% brightness`
      }
    />
  );
}
