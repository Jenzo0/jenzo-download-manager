cask "jenzo-download-manager" do
  arch arm: "aarch64", intel: "x64"

  version "1.0.1"
  # TODO(release): populate with scripts/update-packaging.mjs after publishing the tag
  sha256 arm:   "REPLACE_WITH_MACOS_ARM64_SHA256_ON_PUBLISH",
         intel: "REPLACE_WITH_MACOS_X64_SHA256_ON_PUBLISH"

  url "https://github.com/Jenzo0/jenzo-download-manager/releases/download/v#{version}/Jenzo.Download.Manager_#{version}_#{arch}.dmg",
      verified: "github.com/Jenzo0/jenzo-download-manager/"
  name "Jenzo Download Manager"
  desc "Multi-connection download manager, BitTorrent client (JTM), video downloader, and AI model hub"
  homepage "https://github.com/Jenzo0/jenzo-download-manager"

  livecheck do
    url :url
    strategy :github_latest
  end

  app "Jenzo Download Manager.app"

  zap trash: [
    "~/Library/Application Support/dev.jenzo.manager",
    "~/Library/Caches/dev.jenzo.manager",
    "~/Library/Preferences/dev.jenzo.manager.plist",
    "~/Library/Saved Application State/dev.jenzo.manager.savedState",
  ]
end
