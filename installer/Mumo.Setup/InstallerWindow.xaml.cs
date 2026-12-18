using System;
using System.ComponentModel;
using System.Windows;
using System.Windows.Input;
using System.Windows.Media.Animation;
using System.Windows.Interop;
using Forms = System.Windows.Forms;

namespace Mumo.Setup;

public partial class InstallerWindow : Window
{
    private const double CollapsedWindowHeight = 400;
    private const double ExpandedWindowHeight = 500;
    private readonly InstallerViewModel viewModel;

    internal InstallerWindow(InstallerViewModel model)
    {
        InitializeComponent();
        viewModel = model;
        viewModel.CloseRequested += (_, _) => Close();
        DataContext = model;
        Loaded += (_, _) => viewModel.Start(new WindowInteropHelper(this).Handle);
    }

    private void TitleBar_MouseLeftButtonDown(object sender, MouseButtonEventArgs e)
    {
        if (e.ChangedButton == MouseButton.Left)
        {
            DragMove();
        }
    }

    private void CloseButton_Click(object sender, RoutedEventArgs e)
    {
        Close();
    }

    private void PrimaryAction_Click(object sender, RoutedEventArgs e)
    {
        if (viewModel.CustomSettingsVisible)
        {
            SetCustomSettingsVisible(false);
        }

        viewModel.RunPrimaryAction();
    }

    private void Privacy_Click(object sender, RoutedEventArgs e)
    {
        using var stream = typeof(InstallerWindow).Assembly.GetManifestResourceStream("Mumo.PRIVACY.md");
        using var reader = new System.IO.StreamReader(stream);
        var policy = new System.Windows.Controls.TextBox
        {
            Text = reader.ReadToEnd().Replace("## ", "").Replace("# ", ""),
            IsReadOnly = true,
            TextWrapping = TextWrapping.Wrap,
            VerticalScrollBarVisibility = System.Windows.Controls.ScrollBarVisibility.Auto,
            Padding = new Thickness(16),
            BorderThickness = new Thickness(0),
            FontSize = 14
        };
        var dialog = new Window
        {
            Owner = this,
            Title = Ui.Text["privacy"],
            WindowStartupLocation = WindowStartupLocation.CenterOwner,
            Width = ActualWidth,
            Height = Math.Min(560, SystemParameters.WorkArea.Height),
            ShowInTaskbar = false,
            Content = policy
        };
        dialog.ShowDialog();
    }

    private void CustomSettingsButton_Click(object sender, RoutedEventArgs e)
    {
        SetCustomSettingsVisible(!viewModel.CustomSettingsVisible);
    }

    private void BrowseButton_Click(object sender, RoutedEventArgs e)
    {
        using var dialog = new Forms.FolderBrowserDialog
        {
            Description = Ui.Text["select"],
            SelectedPath = viewModel.InstallFolder,
            ShowNewFolderButton = true
        };

        if (dialog.ShowDialog() == Forms.DialogResult.OK)
        {
            viewModel.InstallFolder = dialog.SelectedPath;
        }
    }

    private void SetCustomSettingsVisible(bool isVisible)
    {
        if (isVisible)
        {
            viewModel.CustomSettingsVisible = true;
        }

        var targetHeight = isVisible ? ExpandedWindowHeight : CollapsedWindowHeight;
        if (!SystemParameters.ClientAreaAnimation)
        {
            Height = targetHeight;
            viewModel.CustomSettingsVisible = isVisible;
            return;
        }
        var animation = new DoubleAnimation
        {
            From = ActualHeight,
            To = targetHeight,
            Duration = TimeSpan.FromMilliseconds(180),
            EasingFunction = new CubicEase
            {
                EasingMode = EasingMode.EaseOut
            }
        };

        animation.Completed += (_, _) =>
        {
            BeginAnimation(HeightProperty, null);
            Height = targetHeight;

            if (!isVisible)
            {
                viewModel.CustomSettingsVisible = false;
            }
        };

        BeginAnimation(HeightProperty, animation, HandoffBehavior.SnapshotAndReplace);
    }

    protected override void OnClosing(CancelEventArgs e)
    {
        if (!viewModel.CanClose)
        {
            e.Cancel = true;
            return;
        }

        base.OnClosing(e);
    }
}
