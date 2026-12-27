// Comet with a computer paired that runs Comet too (COMET_DEMO_PAIR: what its
// code says), and the way to its screen.
import { open } from "./open";

export const paired = async () => {
  const app = await open("..", { network: "live", colorScheme: "dark" });
  await app.waitFor("添加电脑", { timeout: 20000 });
  await app.wait(500);
  await app.press("添加电脑");
  await app.waitFor("扫码配对");
  await app.wait(700);
  await app.press("扫码配对");
  await app.wait(1600);
  await app.press("完成");
  await app.waitFor("给结账页加上 Apple Pay", { timeout: 20000 });
  /** To what there is to look at. */
  const enter = async () => {
    await app.wait(700);
    await app.press("label:电脑菜单");
    await app.chooseMenuItem("远程桌面");
    await app.waitFor("打开的窗口", { timeout: 15000 });
    await app.wait(900);
  };
  /** To the whole desktop. */
  const whole = async () => {
    await enter();
    await app.press("label:整个桌面");
    await app.waitFor("label:触控板模式", { timeout: 15000 });
    await app.wait(900);
  };
  return { app, enter, whole };
};
