# Dot-sourced by verify.ps1 -Taskbar or -ShellLists. Store counts, not other application titles.
Add-Type -Path (Join-Path $PSScriptRoot 'Control.cs')
function Read-ShellEntries([IntPtr]$window,[string]$area) {
    $deadline=[DateTime]::UtcNow.AddSeconds(2)
    do {
        $roots=[Collections.Generic.HashSet[IntPtr]]::new()
        [void]$roots.Add($window)
        if($area -eq 'CtrlAltTab'){
            # The input island and the accessible content can use different Shell HWNDs.
            $island=[IntPtr]::Zero
            for($i=0;$i -lt 64;$i++){
                $island=[Probe]::FindWindowExW(0,$island,'XamlExplorerHostIslandWindow',$null)
                if(!$island){break}
                if([Probe]::Pid($island) -ne [Probe]::Pid($window) -or ![Probe]::IsWindowVisible($island) -or [Probe]::Cloaked($island) -ne 0){continue}
                [void]$roots.Add($island)
                $bridge=[Probe]::FindWindowExW($island,0,'Windows.UI.Composition.DesktopWindowContentBridge',$null)
                if($bridge){[void]$roots.Add($bridge)}
            }
        }
        $controls=0
        $probes=0
        $count=0
        $trees=@(foreach($candidate in $roots){[Windows.Automation.AutomationElement]::FromHandle($candidate)})
        if($area -eq 'CtrlAltTab'){
            # A WinUI island can expose a different accessibility root for keyboard focus.
            $focus=[Windows.Automation.AutomationElement]::FocusedElement
            $shellPid=[Probe]::Pid($window)
            if($focus -and $focus.Current.ProcessId -eq $shellPid){
                $walker=[Windows.Automation.TreeWalker]::RawViewWalker
                for($i=0;$i -lt 24;$i++){
                    $up=$walker.GetParent($focus)
                    if(!$up -or $up.Current.ProcessId -ne $shellPid){break}
                    $focus=$up
                }
                $trees+=$focus
            }
        }
        foreach($tree in $trees){
            if(!$tree){continue}
            $nodes=$tree.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition)
            $count+=$nodes.Count
            foreach($node in $nodes){
                $label=$node.Current.Name
                if($label -like '*PhaseZeroNormalWindow*'){$controls++}
                if($label -like '*DesktopHostProbe*' -or $label -like '*DesktopTiles · 桌面集成验证*' -or
                   ($probeCaption -and $label -like "*$probeCaption*")){$probes++}
            }
        }
        if($controls -or $area -eq 'Taskbar' -or ![Probe]::IsWindowVisible($window)){break}
        Start-Sleep -Milliseconds 150
    }while([DateTime]::UtcNow -lt $deadline)
    $lists[$area]=[ordered]@{Roots=$roots.Count;Nodes=$count;ControlMatches=$controls;ProbeMatches=$probes}

    Test-Condition ($probes -eq 0) "Found a card in $area"
}
$lists['WithProbes']=Get-TaskbarButtonCount
Test-Condition ($lists.WithProbes -gt 0 -and $lists.BeforeLaunch -eq $lists.WithProbes) 'Taskbar count changed with probes or inaccessible'
$control=[ControlWindow]::new($true)
try{
    Start-Sleep -Milliseconds 700
    $taskbarWindow=[Probe]::FindWindowExW(0,0,'Shell_TrayWnd',$null)
    if(!$taskbarWindow){throw "Taskbar unavailable"}
    Read-ShellEntries $taskbarWindow 'Taskbar'
    # Grouped taskbar buttons display the application name, not the caption.
    $lists['WithControl']=Get-TaskbarButtonCount
    Test-Condition ($lists.WithControl -eq $lists.WithProbes+1) 'Missing ordinary taskbar button'
    $lists['Maximized']=$control.Maximized
    $lists['NormalBand']=([Probe]::GetWindowLongW($control.Handle,-20) -band 8) -eq 0
    $lists['AboveAllCards']=@($handles.Values | Where-Object {![Probe]::Above($control.Handle,$_)}).Count -eq 0
    Test-Condition ($lists.Maximized -and $lists.NormalBand -and $lists.AboveAllCards) 'Maximized ordinary window not above all probes'
    if(!$ShellLists){return}
    $original=[Probe]::GetForegroundWindow()
    if(!$original -or [Probe]::IsDesktop($original) -or $original -ne $initial){throw 'No stable foreground for task switcher test'}
    $originalVisible=[Probe]::IsWindowVisible($original)
    $originalPid=[Probe]::Pid($original)
    [Probe]::ShowSwitcher()
    Start-Sleep -Milliseconds 700
    $switcher=[Probe]::GetForegroundWindow()
    $switchClass=[Probe]::ClassOf($switcher)
    $lists['ForegroundClass']=$switchClass
    if(!$switcher -or ($switcher -eq $original -and $originalVisible) -or $switchClass -notin @('XamlExplorerHostIslandWindow','MultitaskingViewFrame','TaskSwitcherWnd','TaskSwitcher','Windows.UI.Core.CoreWindow')){
        throw "Did not detect the task switcher"
    }
    try{
        Read-ShellEntries $switcher 'CtrlAltTab'
    }finally{
        [Probe]::CloseSwitcher($switcher)
    }
    Start-Sleep -Milliseconds 1000
    $afterSwitch=[Probe]::GetForegroundWindow()
    if($originalVisible -and $afterSwitch -eq $switcher -and ![Probe]::IsWindowVisible($switcher) -and [Probe]::Pid($original) -eq $originalPid){
        [void][Probe]::SetForegroundWindow($original)
        Start-Sleep -Milliseconds 250
        $afterSwitch=[Probe]::GetForegroundWindow()
    }
    Test-Condition ($lists.CtrlAltTab.ControlMatches -gt 0) 'Missing control in CtrlAltTab'
    $lists['RestoredForeground']=($afterSwitch -eq $original)
    $lists['IsControlForeground']=($afterSwitch -eq $control.Handle)
    Test-Condition (![Probe]::IsWindowVisible($switcher) -and [Probe]::ClassOf($afterSwitch) -ne [Probe]::ClassName) 'Switcher stayed visible or activated probe'
}finally{
    $control.Dispose()
    Start-Sleep -Milliseconds 600
    $lists['AfterControlClosed']=Get-TaskbarButtonCount
    Test-Condition ($lists.AfterControlClosed -eq $lists.WithProbes) 'Taskbar button did not disappear'
    $lists | ConvertTo-Json -Compress
}
