// The language is the system's, or the one chosen in the settings. All other
// tests see the app in Chinese.
import { expect, test } from "nsh/test";
import { open } from "./open";

for (const [locale, words] of [
  ["en-GB", "No computers yet"],
  ["zh-Hant-TW", "还没有电脑"],
  // It has neither: English.
  ["fr-FR", "No computers yet"],
]) {
  test(`speaks as the system does, ${locale}`, async () => {
    const app = await open("..", { locale });
    await app.waitFor(words);
  });
}

// What has no text shows its key.
const keys = (app: { texts(): string[] }) => app.texts().filter((t) => /^((en|zh)[\w-]*\.)?[a-z_]+(\.[a-z_0-9]+)+$/.test(t));

// With a computer (COMET_DEMO): without one there is no way to the settings yet.
for (const pages of [
  ["Computers", "Appearance", "Terminal theme", "Terminal"],
  ["Keyboard", "Alerts", "Privacy & security", "About"],
]) {
  test(`the settings in English, from ${pages[0]}`, async () => {
    const app = await open("..", { locale: "en-US" });
    await app.press("label:Settings");
    await app.wait(700);
    expect(keys(app)).toEqual([]);
    for (const page of pages) {
      await app.press(page);
      await app.wait(500);
      expect(keys(app)).toEqual([]);
      await app.press("label:Back");
      await app.wait(500);
    }
  });
}

test("the settings in another language at once", async () => {
  const app = await open("..", { locale: "en-US" });
  await app.press("label:Settings");
  await app.wait(700);
  await app.press("General");
  await app.wait(500);
  expect(keys(app)).toEqual([]);
  await app.press("label:Language");
  await app.chooseMenuItem("简体中文");
  await app.waitFor("连接后回到上次的标签");
  expect(app.texts()).not.toContain("Return to the last tab after connecting");
  await app.press("label:语言");
  await app.chooseMenuItem("跟随系统");
  await app.waitFor("Return to the last tab after connecting");
  await app.press("label:Back");
  await app.wait(500);
  expect(app.texts()).toContain("Privacy & security");
});
