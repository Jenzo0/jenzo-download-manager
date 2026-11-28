cask "jenzo-download-manager" do
  arch arm: "aarch64", intel: "x64"

  version "1.0.2"
  sha256 arm:   "3f8c76d7bdd8ef95984c2f36458f7b87de0644bfd2dc7491fe59e690fd670623",
         intel: "a6043e3ffa6f2e583919af9041c10185b50b7cec0b9d1a19a2d2207bae427664"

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
