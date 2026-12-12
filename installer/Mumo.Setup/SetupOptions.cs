using System;
using System.Linq;
using System.Text.RegularExpressions;
using WixToolset.Mba.Core;

namespace Mumo.Setup;

internal sealed class SetupOptions
{
    public const string Usage = "MumoSetup.exe [/install | /updateonly | /repair | /uninstall]\n" +
        "[/passive | /P | /quiet | /silent | /verysilent | /S]\n" +
        "[/currentuser] [/DIR=\"C:\\Apps\\Mumo\" | /D=C:\\Apps\\Mumo]\n" +
        "[/norestart] [/log <file>] [/R [/ARGS ...]]";
    public bool Quiet { get; private set; }
    public bool Passive { get; private set; }
    public bool Update { get; private set; }
    public bool Launch { get; private set; }
    public bool Help { get; private set; }
    public string? Folder { get; private set; }
    public string Arguments { get; private set; } = "";

    public static SetupOptions Parse(LaunchAction action, Display display, string[] args)
    {
        var options = new SetupOptions
        {
            Quiet = display is Display.None or Display.Embedded,
            Passive = display == Display.Passive,
            Help = action == LaunchAction.Help
        };
        for (int i = 0; i < args.Length; i++)
        {
            var arg = args[i];
            var split = arg.IndexOf('=');
            var key = (split < 0 ? arg : arg.Substring(0, split)).ToUpperInvariant();
            if (key is "/D" or "/DIR" or "INSTALLFOLDER")
            {
                if (split < 0 || options.Folder != null) throw new ArgumentException();
                options.Folder = arg.Substring(split + 1);
                // NSIS accepts an unquoted /D path as the last option.
                if (key == "/D")
                    while (i + 1 < args.Length && !args[i + 1].StartsWith("/") && !args[i + 1].StartsWith("-"))
                        options.Folder += " " + args[++i];
                continue;
            }

            switch (arg.ToUpperInvariant())
            {
                case "/S": case "/SILENT": case "/VERYSILENT": case "/QUIET": options.Quiet = true; break;
                case "/P": case "/PASSIVE": options.Passive = true; break;
                case "/UPDATEONLY": options.Passive = options.Update = true; break;
                case "/INSTALL": case "/UPDATE": break;
                case "/CURRENTUSER": case "/NORESTART": case "-NORESTART": case "/SUPPRESSMSGBOXES": break;
                case "/R": options.Launch = true; break;
                case "/?": case "/HELP": options.Help = true; break;
                case "/ARGS" when options.Launch:
                    options.Arguments = string.Join(" ", args.Skip(i + 1).Select(Quote));
                    i = args.Length;
                    break;
                default: throw new ArgumentException();
            }
        }

        if (action is not (LaunchAction.Install or LaunchAction.Modify or LaunchAction.Repair
            or LaunchAction.Uninstall or LaunchAction.Help)
            || (action == LaunchAction.Uninstall && options.Launch)
            || (action != LaunchAction.Install && (options.Update || options.Folder != null)))
            throw new ArgumentException();
        return options;
    }

    // Escape slashes before a quote and double trailing slashes before the closing quote.
    private static string Quote(string value) =>
        "\"" + Regex.Replace(value, @"(\\*)(""|$)", m =>
            m.Groups[1].Value + m.Groups[1].Value + (m.Groups[2].Length == 0 ? "" : "\\\"")) + "\"";
}
