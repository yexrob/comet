// The computer's screen, against a made-up one (COMET_DEMO_SCREEN: its port).
import { test } from "nsh/test";
import { open } from "./open";

for (const colorScheme of ["light", "dark"] as const) {
test(`the screen, its pointer and its keys, ${colorScheme}`, async () => {
  const app = await open("..", { network: "live", colorScheme });
  const shot = (name: string) => app.screenshot(`.nsh/shots/${name}-${colorScheme}.png`);
  await app.waitFor("核对", { timeout: 20000 });
  await app.wait(500);
  await app.press("核对");
  await app.press("一致，继续");
  await app.waitFor("给结账页加上 Apple Pay", { timeout: 20000 });
  await app.wait(700);
  await app.press("label:电脑菜单");
  await app.chooseMenuItem("远程桌面");
  await app.waitFor("登录这台电脑的屏幕");
  await app.wait(600);
  await shot("desk-sign");
  await app.type("label:登录密码", "demo");
  await app.press("打开屏幕");
  await app.waitFor("label:触控板模式", { timeout: 15000 });
  await app.wait(900);
  await shot("desk");
  await app.drag("label:电脑屏幕", { x: 0, y: 0 });
  await app.drag("label:电脑屏幕", { x: 60, y: 40 });
  await app.press("label:控制键");
  await app.wait(700);
  await shot("desk-keys");
  await app.press("label:Command");
  await app.wait(700);
  await shot("desk-command");
  await app.press("label:复制（C）");
  await app.press("label:缩放");
  await app.wait(900);
  await shot("desk-near");
  await app.press("label:直接触摸模式");
  await app.drag("label:电脑屏幕", { x: 0, y: 0 });
  await app.press("label:键盘");
  await app.type("label:远程键盘输入", "Hi");
  await app.wait(300);
});
}
