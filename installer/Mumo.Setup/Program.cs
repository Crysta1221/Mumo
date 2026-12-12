using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Security.Cryptography;
using System.Text;
using System.Xml.Linq;
using WixSharp;
using WixSharp.Bootstrapper;

namespace Mumo.Setup;

internal static class Program
{
    private static readonly Guid ProductGuid = new("2a54baf1-681e-45ef-9aa7-ae7b9cd1bc48");
    private static readonly Guid BundleUpgradeCode = new("57d6d3cb-9b18-412f-80f8-9aad3e0635cf");

    [STAThread]
    private static int Main(string[] args)
    {
        try
        {
            var options = BuildOptions.Parse(args);
            BuildInstaller(options);
            return 0;
        }
        catch (Exception exception)
        {
            Console.Error.WriteLine(exception);
            return 1;
        }
    }

    private static void BuildInstaller(BuildOptions options)
    {
        WixExtension.UI.PreferredVersion = "4.0.6";
        WixExtension.Bal.PreferredVersion = "4.0.6";
        WixExtension.NetFx.PreferredVersion = "4.0.6";

        var assetsDirectory = Path.GetFullPath(
            Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "Assets"));
        var iconPath = Path.Combine(assetsDirectory, "icon.ico");
        var intermediateDirectory = Path.Combine(options.OutputDirectory, "intermediate");

        Directory.CreateDirectory(options.OutputDirectory);
        Directory.CreateDirectory(intermediateDirectory);

        var appFile = new WixSharp.File(
            new Id("MumoExecutable"),
            options.AppExecutable,
            new FileShortcut("Mumo", "%ProgramMenu%")
            {
                WorkingDirectory = "INSTALLDIR"
            });

        var worker = Path.Combine(Path.GetDirectoryName(options.AppExecutable)!, "tts", "mumo-tts-com-x86.exe");
        if (!System.IO.File.Exists(worker))
            throw new FileNotFoundException("Missing the x86 speech worker.", worker);

        var product = new Project("Mumo",
            // Setup checks the running app itself. Never ask Restart Manager
            // to close applications or restart them during an unattended update.
            new Property("MSIRESTARTMANAGERCONTROL", "Disable"),
            new Dir(new Id("INSTALLDIR"), @"%LocalAppDataFolder%\Programs\Mumo",
                appFile,
                new Dir("tts", new WixSharp.File(new Id("SpeechWorker"), worker))))
        {
            GUID = ProductGuid,
            // A major-upgrade MSI needs a new ProductCode for every build,
            // including rebuilt installers with the same display version.
            ProductId = Guid.NewGuid(),
            Version = options.Version,
            Platform = Platform.x64,
            Scope = InstallScope.perUser,
            Language = "ja-JP",
            Codepage = "932",
            OutDir = intermediateDirectory,
            OutFileName = $"Mumo_{options.Version}",
            MajorUpgrade = new MajorUpgrade
            {
                AllowSameVersionUpgrades = true,
                Schedule = UpgradeSchedule.afterInstallInitialize,
                DowngradeErrorMessage = Ui.Text["newer"]
            }
        };

        product.ControlPanelInfo.Manufacturer = "Crysta1221";
        product.ControlPanelInfo.ProductIcon = iconPath;
        product.ControlPanelInfo.Comments = Ui.Text["description"];

        product.ControlPanelInfo.InstallLocation = "[INSTALLDIR]";
        product.WixSourceGenerated += ConfigureUserComponents;

        var expectedMsiPath = Path.Combine(
            intermediateDirectory,
            $"{product.OutFileName}.msi");

        if (System.IO.File.Exists(expectedMsiPath))
        {
            System.IO.File.Delete(expectedMsiPath);
        }

        var msiPath = product.BuildMsi();

        if (!System.IO.File.Exists(msiPath))
        {
            throw new InvalidOperationException("MSI build failed.");
        }

        var bundle = new Bundle(
            "Mumo",
            new MsiPackage(msiPath)
            {
                Id = InstallerViewModel.PackageId,
                Compressed = true,
                DisplayInternalUI = false,
                Visible = false,
                MsiProperties = $"INSTALLDIR=[{InstallerViewModel.InstallFolderVariable}]"
            })
        {
            Version = options.Version,
            UpgradeCode = BundleUpgradeCode,
            Manufacturer = "Crysta1221",
            IconFile = iconPath,
            OutDir = options.OutputDirectory,
            OutFileName = Path.GetFileNameWithoutExtension(options.OutputPath),
            Application = new ManagedBootstrapperApplication("%this%"),
            Variables =
            [
                new Variable(InstallerViewModel.InstallFolderVariable) { Persisted = true },
                new Variable(
                    InstallerViewModel.BundleVersionVariable,
                    options.Version.ToString())
            ]
        };

        if (System.IO.File.Exists(options.OutputPath))
        {
            System.IO.File.Delete(options.OutputPath);
        }

        var setupPath = bundle.Build();

        if (!System.IO.File.Exists(setupPath))
        {
            throw new InvalidOperationException("Bundle build failed.");
        }

        WriteSha256Checksum(setupPath);
    }

    private static void WriteSha256Checksum(string filePath)
    {
        using var sha256 = SHA256.Create();
        using var stream = System.IO.File.OpenRead(filePath);
        var digest = BitConverter.ToString(sha256.ComputeHash(stream))
            .Replace("-", "")
            .ToLowerInvariant();
        var fileName = Path.GetFileName(filePath);
        var checksumPath = filePath + ".sha256";
        System.IO.File.WriteAllText(
            checksumPath,
            $"{digest}  {fileName}\n",
            new UTF8Encoding(encoderShouldEmitUTF8Identifier: false));
    }

    private static void ConfigureUserComponents(XDocument document)
    {
        var ns = document.Root!.Name.Namespace;
        // Do not create or remove the user's shared Programs or Start Menu folder.
        document.Descendants().Where(node =>
            node.Name.LocalName is "Component" or "ComponentRef" &&
            (string?)node.Attribute("Id") is "Programs" or "Component.ProgramMenuFolder.EmptyDirectory")
            .Remove();

        // Replace WixSharp's shared Software\WixSharp\Used with distinct HKCU
        // key paths. Keep the install directory available across bundle upgrades.
        foreach (var file in document.Descendants(ns + "File"))
        {
            var key = file.Parent!.Element(ns + "RegistryKey")!;
            var value = key.Element(ns + "RegistryValue")!;
            var main = (string?)file.Attribute("Id") == "MumoExecutable";
            key.SetAttributeValue("Key", InstallFolderResolver.Key);
            value.SetAttributeValue("Name", main ? "InstallFolder" : "SpeechWorker");
            value.SetAttributeValue("Value", main ? "[INSTALLDIR]" : "[#SpeechWorker]");
        }
    }

    private sealed class BuildOptions
    {
        private BuildOptions(string appExecutable, Version version, string outputPath)
        {
            AppExecutable = appExecutable;
            Version = version;
            OutputPath = outputPath;
            OutputDirectory = Path.GetDirectoryName(outputPath)
                ?? throw new ArgumentException("Cannot resolve the output directory.");
        }

        public string AppExecutable { get; }

        public Version Version { get; }

        public string OutputPath { get; }

        public string OutputDirectory { get; }

        public static BuildOptions Parse(IReadOnlyList<string> args)
        {
            string? appExecutable = null;
            string? version = null;
            string? outputPath = null;

            for (var index = 0; index < args.Count; index++)
            {
                var value = index + 1 < args.Count ? args[index + 1] : null;

                switch (args[index])
                {
                    case "--app-exe":
                        appExecutable = value;
                        index++;
                        break;
                    case "--version":
                        version = value;
                        index++;
                        break;
                    case "--output":
                        outputPath = value;
                        index++;
                        break;
                    default:
                        throw new ArgumentException($"Unexpected option: {args[index]}");
                }
            }

            if (string.IsNullOrWhiteSpace(appExecutable))
            {
                throw new ArgumentException("Missing --app-exe.");
            }

            appExecutable = Path.GetFullPath(appExecutable);

            if (!System.IO.File.Exists(appExecutable))
            {
                throw new FileNotFoundException("Missing mumo.exe.", appExecutable);
            }

            if (!System.Version.TryParse(version, out var parsedVersion))
            {
                throw new ArgumentException("Invalid --version.");
            }

            if (parsedVersion.Major > 255 || parsedVersion.Minor > 255 ||
                parsedVersion.Build is < 0 or > 65535 || parsedVersion.Revision > 0)
                throw new ArgumentException("Expected an MSI version in the range 0.0.0 through 255.255.65535.");
            parsedVersion = new Version(parsedVersion.Major, parsedVersion.Minor, parsedVersion.Build, 0);

            outputPath = Path.GetFullPath(
                outputPath ?? Path.Combine(
                    Environment.CurrentDirectory,
                    "installer",
                    "output",
                    $"Mumo_{parsedVersion.ToString(3)}_x64-setup.exe"));

            return new BuildOptions(appExecutable, parsedVersion, outputPath);
        }
    }
}
