cask "jenzo-download-manager" do
  arch arm:   "479ca3fc6dcbed8e2331ff3bc31f793166504c46bb337821a208214526fb011b", intel: "1fd5e573490e912f4c5c638f21604c16b2ed83df7674d9966b02a7ef8fc08fa1"

  version "1.0.1"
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
