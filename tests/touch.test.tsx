// The keyboard comes for a tap where one types, not for a finger that scrolls
// and not for a click on something a program shows. The row of keys is always
// there, only unseen, so each state is a picture to look at.
import { test } from "nsh/test";
import { open } from "./open";

test("what brings the keyboard", async () => {
  const app = await open("..", { network: "live", colorScheme: "light" });
  const screen = "label:终端画面";
  const shot = (name: string) => app.screenshot(`.nsh/shots/touch-${name}.png`);
  await app.waitFor("核对", { timeout: 20000 });
  await app.wait(500);
  await app.press("核对");
  await app.press("一致，继续");
  await app.waitFor("bash", { timeout: 20000 });
  await app.wait(700);
  await app.press("bash >> nth=0");
  await app.wait(1500);
  await app.drag(screen, { x: 0, y: -160 });
  await app.wait(700);
  await shot("1-scrolled");
  await app.press(screen);
  await app.wait(700);
  await shot("2-tapped");
  // A program that takes clicks, with its line at the bottom.
  await app.type("label:终端输入", "printf '\\033[?1000h\\033[40;1H'");
  await app.keyboard.press("enter");
  await app.wait(500);
  await app.press("label:收起键盘");
  await app.wait(700);
  await shot("3-put-away");
  await app.press(screen);
  await app.wait(700);
  await shot("4-clicked");
  await app.drag(screen, { x: 0, y: 160 });
  await app.wait(700);
  await shot("5-scrolled");
}, 60000);
