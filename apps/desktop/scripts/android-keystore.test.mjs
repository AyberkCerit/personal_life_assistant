import { describe, expect, it } from "vitest";
import { KEY_ALIAS, parseProperties, renderProperties } from "./android-keystore.mjs";

describe("android keystore properties", () => {
  it("round-trips the three values the Gradle build reads", () => {
    const text = renderProperties({ storeFile: "/home/x/.pla/android/pla-upload.jks", password: "a=b-c", keyAlias: KEY_ALIAS });
    expect(parseProperties(text)).toEqual({
      storeFile: "/home/x/.pla/android/pla-upload.jks",
      password: "a=b-c",
      keyAlias: "pla-upload",
    });
  });

  it("skips comments and blank lines", () => {
    expect(parseProperties("# c\n\n keyAlias = k \n")).toEqual({ keyAlias: "k" });
  });
});
