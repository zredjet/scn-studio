// AI の操作のマーク（緑青の ✦。docs/ui/decisions-v1.md の U07、モック 00-components.html の形）。
// 副のボタンの中に置いて、AI に依頼する操作だと分かるようにする。止まっているボタンでは灰色になる（components.css）。
// 接続先のせいで使えないときは、鍵のマークにする（U03。理由はボタンの説明に書く）。

import { Icon } from "./icons.tsx";

export function AiMark({
  size = 14,
  locked = false,
}: {
  readonly size?: number;
  readonly locked?: boolean;
}) {
  return locked ? (
    <Icon name="lock" size={size - 2} stroke={2} className="ai-lock" />
  ) : (
    <Icon name="ai" size={size} className="ai-mark" />
  );
}
