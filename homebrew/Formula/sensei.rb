# Homebrew formula for the Sensei CLI tools.
# Installs: senseid (daemon), sensei (CLI), sensei-mcp (MCP server)
#
#   brew install sensei-hq/tap/sensei
#
# Binaries come from the public, binaries-only sensei-hq/sensei-releases repo.
# The source repo is private, so there is no --HEAD (source) install (#538);
# developers build with `make install`.

class Sensei < Formula
  desc "AI development intelligence — CLI, daemon, and MCP server"
  homepage "https://sensei-hq.com/sensei"
  version "0.31.2"

  # Release archives built by GitHub Actions (release.yml).
  # Each tarball contains a single directory named after the artifact
  # (e.g. sensei-macos-arm64/) holding senseid, sensei, and sensei-mcp.
  if OS.mac? && Hardware::CPU.arm?
    url "https://github.com/sensei-hq/sensei-releases/releases/download/v#{version}/sensei-macos-arm64.tar.gz"
    sha256 "REPLACE_WITH_ARM64_SHA256"
  elsif OS.mac? && Hardware::CPU.intel?
    url "https://github.com/sensei-hq/sensei-releases/releases/download/v#{version}/sensei-macos-x86_64.tar.gz"
    sha256 "REPLACE_WITH_X86_64_SHA256"
  elsif OS.linux? && Hardware::CPU.arm?
    url "https://github.com/sensei-hq/sensei-releases/releases/download/v#{version}/sensei-linux-arm64.tar.gz"
    sha256 "REPLACE_WITH_LINUX_ARM64_SHA256"
  else
    url "https://github.com/sensei-hq/sensei-releases/releases/download/v#{version}/sensei-linux-x86_64.tar.gz"
    sha256 "REPLACE_WITH_LINUX_X86_64_SHA256"
  end

  # Runtime dep — sensei requires PostgreSQL >= 17; bootstrap selects the
  # newest installed major >= 17 (or starts the running one). 19 is the
  # fresh-install pin: Homebrew's current latest major, which the pgvector
  # formula builds for. Bump deliberately per release — tracking the
  # unversioned formula here would flip majors on `brew upgrade` and
  # orphan the data directory.
  depends_on "postgresql@19"

  def install
    # Binaries live in the platform-specific subdirectory inside the tarball.
    arch_dir = Dir["*/"].first || ""
    bin.install "#{arch_dir}sensei"
    bin.install "#{arch_dir}senseid"
    bin.install "#{arch_dir}sensei-mcp"
    # Signed release-toggle manifest (#135): the daemon reads it from the
    # executable's own directory (keg bin/), so it must install beside the
    # binaries — bin.install lands it there.
    bin.install "#{arch_dir}toggles.manifest.json"

    # Adhoc codesign on macOS so the Tauri sidecar can spawn them.
    # (macOS Sequoia Code Signing Monitor at level 2 requires this.)
    if OS.mac?
      %w[senseid sensei sensei-mcp].each do |name|
        system "codesign", "--sign", "-", "--options", "runtime", "--force",
               bin/name
      end
    end
  end

  def post_install
    (Pathname.new(Dir.home) / ".sensei").mkpath
  end

  service do
    run [opt_bin/"senseid"]
    keep_alive true
    log_path var/"log/sensei.log"
    error_log_path var/"log/sensei.error.log"
    working_dir Dir.home
    environment_variables HOME: Dir.home, PATH: "#{HOMEBREW_PREFIX}/bin:/usr/local/bin:/usr/bin:/bin"
  end

  def caveats
    <<~EOS
      Installed sensei binaries (port 7744, db sensei, dir ~/.sensei/).

      Start the daemon:

        brew services start sensei   # managed by launchd, restarts on crash
        # or, for a foreground process:
        sensei start

      Configure sensei for your AI coding platform:

        sensei install --acp claude-code   # or cursor, windsurf
        sensei scan ~/Developer            # scan and index your repos

      Before uninstalling:

        sensei stop
        sensei uninstall

      Note: Homebrew formulas have no uninstall hook, so this step is manual.
    EOS
  end

  test do
    system "#{bin}/sensei", "--version"
  end
end
