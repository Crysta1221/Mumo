using System;
using System.Diagnostics;
using System.IO;
using System.Windows;
using WixToolset.Mba.Core;

[assembly: BootstrapperApplicationFactory(typeof(Mumo.Setup.MumoBootstrapperFactory))]

namespace Mumo.Setup;

public sealed class MumoBootstrapperFactory : BaseBootstrapperApplicationFactory
{
    protected override IBootstrapperApplication Create(IEngine engine, IBootstrapperCommand command)
        => new MumoBootstrapper(engine, command);
}

public sealed class MumoBootstrapper : BootstrapperApplication
{
    public MumoBootstrapper(IEngine engine, IBootstrapperCommand command) : base(engine)
    {
        Engine = engine;
        Command = command;
    }

    public IEngine Engine { get; }
    public IBootstrapperCommand Command { get; }

    protected override void Run()
    {
        int code;
        try
        {
            code = RunSetup();
        }
        catch (Exception error)
        {
            Engine.Log(LogLevel.Error, error.ToString());
            code = 1603;
        }
        Engine.Quit(code);
    }

    private int RunSetup()
    {
        SetupOptions options;
        try
        {
            // Burn consumes its own switches before handing the remainder to the BA.
            var args = string.IsNullOrWhiteSpace(Command.CommandLine)
                ? Array.Empty<string>()
                : BootstrapperCommand.ParseCommandLineToArgs(Command.CommandLine);
            options = SetupOptions.Parse(Command.Action, Command.Display, args);
        }
        catch (ArgumentException)
        {
            Engine.Log(LogLevel.Error, Ui.Text["badArgs"] + "\n" + SetupOptions.Usage);
            return 87;
        }
        if (options.Help)
        {
            Engine.Log(LogLevel.Standard, SetupOptions.Usage);
            if (!options.Quiet)
                MessageBox.Show(SetupOptions.Usage, Ui.Text["usage"]);
            return 0;
        }

        var model = new InstallerViewModel(this, options);
        if (options.Quiet)
            HeadlessBootstrapperRunner.Run(model);
        else
            new InstallerWindow(model).ShowDialog();

        if (model.ExitCode == 0 && options.Launch && model.CanLaunch)
        {
            return LaunchApp(model.InstallFolder, options);
        }
        return model.ExitCode;
    }

    private int LaunchApp(string folder, SetupOptions options)
    {
        try
        {
            using var process = Process.Start(new ProcessStartInfo
            {
                FileName = Path.Combine(folder, "mumo.exe"),
                Arguments = options.Arguments,
                WorkingDirectory = folder,
                UseShellExecute = false
            }) ?? throw new InvalidOperationException("Mumo did not start.");
            return 0;
        }
        catch (Exception error) when (error is System.ComponentModel.Win32Exception
            or InvalidOperationException or IOException or UnauthorizedAccessException or ArgumentException)
        {
            Engine.Log(LogLevel.Error, error.ToString());
            if (!options.Quiet)
                MessageBox.Show(Ui.Text["launch_failed"], Ui.Text["title"], MessageBoxButton.OK, MessageBoxImage.Warning);
            return 1603;
        }
    }
}
