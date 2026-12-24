// The pages of the settings, without a computer.
import { expect, test } from "nsh/test";
import { open } from "./open";

for (const colorScheme of ["light", "dark"] as const) {
test(`settings, ${colorScheme}`, async () => {
  const app = await open("..", { colorScheme });
  const shot = (name: string) => app.screenshot(`.nsh/shots/${name}-${colorScheme}.png`);
  await app.press("label:设置");
  await app.wait(700);
  await shot("settings");
  const visit = async (name: string, file: string, act?: () => Promise<void>) => {
    await app.press(name);
    await app.wait(500);
    await act?.();
    await app.wait(150);
    await shot(file);
    await app.press("label:返回");
    await app.wait(500);
  };
  await visit("终端主题", "set-theme", () => app.press("label:石墨"));
  await visit("外观", "set-look");
  await visit("终端", "set-terminal", async () => {
    await app.press("label:行高增大");
    await app.press("label:字体");
    await app.chooseMenuItem("Menlo");
    expect(app.texts()).toContain("+5%");
  });
  await visit("键盘", "set-keyboard", async () => {
    await app.press("label:左右间隔减小");
    await app.press("label:按键 ~");
    expect(app.texts()).toContain("0.11 秒");
  });
  await visit("关于", "set-about");
  expect(app.texts()).toContain("石墨");
});
}
