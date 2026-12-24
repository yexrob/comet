// Pictures in a terminal, by way of Comet on the computer. (Mosh, which a
// computer added by hand may use, carries none.) What is drawn is looked at
// from outside: the screenshot has to hold the picture's colors.
import { test } from "nsh/test";
import { open } from "./open";

test("a terminal has pictures", async () => {
  const app = await open("..", { network: "live", colorScheme: "light" });
  await app.waitFor("添加电脑", { timeout: 20000 });
  await app.wait(500);
  await app.press("添加电脑");
  await app.waitFor("扫码配对");
  await app.wait(700);
  await app.press("扫码配对");
  await app.wait(1600);
  await app.press("完成");
  await app.waitFor("图表", { timeout: 20000 });
  await app.wait(700);
  await app.press("图表");
  await app.wait(2500);
  // What was drawn before it was opened is gone: a multiplexer keeps text.
  await app.press("label:终端画面");
  await app.wait(500);
  await app.keyboard.press("enter");
  await app.wait(1800);
  await app.screenshot(".nsh/shots/plots-paired.png");
});
