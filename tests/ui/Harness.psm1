<# ============================================================================================
   Operating a window through UI Automation
   --------------------------------------------------------------------------------------------
   Windows only. Each function is one traced step. A selector is a table with Id, Role (a UIA control
   type) and Name, which accepts `*`:
   
     @{ Role = 'ListItem'; Name = 'Red Condor*' }
   
   Elements are never looked for by coordinates.
   ============================================================================================ #>

$ErrorActionPreference = 'Stop'
Import-Module (Join-Path $PSScriptRoot 'Trace.psm1')
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing

$script:App = $null
$script:Window = $null

function Start-UiTest([string]$Name, [string]$Output) {
    Start-Trace $Name $Output ${function:Save-Picture} ${function:Save-Tree}
}

<# ============================================================================================
   Evidence
   --------------------------------------------------------------------------------------------
   Every picture is the whole desktop, with the taskbar and the title bar of the window, so that it is
   clear it runs on Windows. The window's own bounds leave out its title bar, which is why they are not
   used. The tree has one line per element, in the order they are read.
   ============================================================================================ #>

function Save-Picture([string]$Path) {
    $bounds = [Windows.Automation.AutomationElement]::RootElement.Current.BoundingRectangle
    $picture = [Drawing.Bitmap]::new([int]$bounds.Width, [int]$bounds.Height)
    $canvas = [Drawing.Graphics]::FromImage($picture)
    try {
        $canvas.CopyFromScreen([int]$bounds.X, [int]$bounds.Y, 0, 0, $picture.Size)
        $picture.Save($Path, [Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $canvas.Dispose()
        $picture.Dispose()
    }
}

function Save-Tree([string]$Path) {
    if (-not $script:Window) { throw 'there is no window' }
    $walker = [Windows.Automation.TreeWalker]::ControlViewWalker
    $lines = [Collections.Generic.List[string]]::new()
    $pending = [Collections.Stack]::new()
    $pending.Push(@($script:Window, 0))
    while ($pending.Count) {
        $element, $depth = $pending.Pop()
        $lines.Add(('  ' * $depth) + (Format-Element $element))
        $child = $walker.GetLastChild($element)
        while ($child) {
            $pending.Push(@($child, ($depth + 1)))
            $child = $walker.GetPreviousSibling($child)
        }
    }
    $lines | Set-Content -Encoding utf8 $Path
}

function Format-Element($Element) {
    $now = $Element.Current
    $role = $now.ControlType.ProgrammaticName -replace '^ControlType\.'
    '{0} "{1}" id="{2}" enabled={3} [{4}]' -f $role, $now.Name, $now.AutomationId, $now.IsEnabled, $now.BoundingRectangle
}

function Format-Selector([hashtable]$Selector) {
    ('Id', 'Role', 'Name' | Where-Object { $Selector[$_] } | ForEach-Object { "$_=$($Selector[$_])" }) -join ' '
}

<# ============================================================================================
   Finding elements
   --------------------------------------------------------------------------------------------
   Everything is looked for again until it is there or the time runs out, and waiting ends at once if
   the app closes. An action needs exactly one match.
   ============================================================================================ #>

function Find-All([hashtable]$Selector) {
    $unknown = $Selector.Keys | Where-Object { $_ -notin 'Id', 'Role', 'Name' }
    if ($unknown -or -not $Selector.Count) { throw "invalid selector: $($Selector.Keys)" }
    $type = [Windows.Automation.AutomationElement]
    $condition = [Windows.Automation.Condition]::TrueCondition
    if ($Selector.Role) {
        $role = [Windows.Automation.ControlType]::($Selector.Role)
        if (-not $role) { throw "unknown role: $($Selector.Role)" }
        $condition = [Windows.Automation.PropertyCondition]::new($type::ControlTypeProperty, $role)
    }
    $script:Window.FindAll([Windows.Automation.TreeScope]::Descendants, $condition) | Where-Object {
        (-not $Selector.Id -or $_.Current.AutomationId -ceq $Selector.Id) -and
        (-not $Selector.Name -or $_.Current.Name -clike $Selector.Name)
    }
}
function Wait-For([scriptblock]$Test, [string]$What, [int]$Seconds) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    do {
        $value = & $Test
        if ($value) { return $value }
        if ($script:App.HasExited) { throw "the app closed with code $($script:App.ExitCode)" }
        Start-Sleep -Milliseconds 100
    } while ($watch.Elapsed.TotalSeconds -lt $Seconds)
    throw "after $Seconds s, still not true: $What"
}

function Find-One([hashtable]$Selector, [int]$Seconds) {
    $found = @(Wait-For { Find-All $Selector } "$(Format-Selector $Selector) exists" $Seconds)
    if ($found.Count -gt 1) { throw "$($found.Count) elements match $(Format-Selector $Selector)" }
    $found[0]
}

function Get-Pattern($Element, $Pattern) {
    $value = $null
    if ($Element.TryGetCurrentPattern($Pattern::Pattern, [ref]$value)) { $value }
}

<# ============================================================================================
   The app
   --------------------------------------------------------------------------------------------
   Its window is found by process and role, because MainWindowHandle may give a hidden helper. The handle
   of the process is read at the start, or its exit code would be lost. Only what was started here is
   ever stopped. The window is maximized so that the pictures show all of it: the screen of the runner
   is smaller than its usual size.
   ============================================================================================ #>

function Start-UiApp([string]$Path, [string[]]$Arguments, [string]$ErrorLog, [int]$Seconds = 30) {
    Invoke-Step 'start' "$(Split-Path -Leaf $Path) $Arguments" {
        $extra = if ($Arguments) { @{ ArgumentList = $Arguments } } else { @{} }
        $script:App = Start-Process $Path @extra -PassThru -RedirectStandardError $ErrorLog
        $null = $script:App.Handle
        $type = [Windows.Automation.AutomationElement]
        $condition = [Windows.Automation.AndCondition]::new(
            [Windows.Automation.PropertyCondition]::new($type::ProcessIdProperty, $script:App.Id),
            [Windows.Automation.PropertyCondition]::new(
                $type::ControlTypeProperty, [Windows.Automation.ControlType]::Window))
        $script:Window = Wait-For {
            $type::RootElement.FindFirst([Windows.Automation.TreeScope]::Children, $condition)
        } 'the app shows a window' $Seconds
        $pattern = Get-Pattern $script:Window ([Windows.Automation.WindowPattern])
        $pattern.SetWindowVisualState([Windows.Automation.WindowVisualState]::Maximized)
    }
}

function Stop-UiApp([int]$Seconds = 10) {
    Invoke-Step 'close' 'window' {
        (Get-Pattern $script:Window ([Windows.Automation.WindowPattern])).Close()
        $closed = $script:App.WaitForExit($Seconds * 1000)
        $script:Window = $null
        if (-not $closed) { throw "still open after $Seconds s" }
        if ($script:App.ExitCode) { throw "the app closed with code $($script:App.ExitCode)" }
    }
}
function Remove-UiApp {
    $script:Window = $null
    if ($script:App -and -not $script:App.HasExited) { $script:App.Kill() }
}

<# ============================================================================================
   Steps of a test
   --------------------------------------------------------------------------------------------
   An element is pressed the way its role allows, without moving the mouse. Text goes in as a whole,
   without a keyboard. Checks give the window a moment to catch up.
   ============================================================================================ #>

function Wait-UiElement([hashtable]$Selector, [switch]$Gone, [int]$Seconds = 10) {
    $action = if ($Gone) { 'wait-gone' } else { 'wait' }
    Invoke-Step $action (Format-Selector $Selector) {
        if ($Gone) {
            $null = Wait-For { -not (Find-All $Selector) } "$(Format-Selector $Selector) is gone" $Seconds
        } else {
            $null = Find-One $Selector $Seconds
        }
    }
}
function Invoke-UiClick([hashtable]$Selector, [int]$Seconds = 10) {
    Invoke-Step 'click' (Format-Selector $Selector) {
        $element = Find-One $Selector $Seconds
        if (-not $element.Current.IsEnabled) { throw 'the element is disabled' }
        if ($pattern = Get-Pattern $element ([Windows.Automation.InvokePattern])) {
            $pattern.Invoke()
        } elseif ($pattern = Get-Pattern $element ([Windows.Automation.TogglePattern])) {
            $pattern.Toggle()
        } elseif ($pattern = Get-Pattern $element ([Windows.Automation.SelectionItemPattern])) {
            $pattern.Select()
        } else {
            throw "it cannot be clicked: $(Format-Element $element)"
        }
    }
}

function Set-UiText([hashtable]$Selector, [string]$Text, [int]$Seconds = 10) {
    Invoke-Step 'write' "$(Format-Selector $Selector) <- $Text" {
        $element = Find-One $Selector $Seconds
        $pattern = Get-Pattern $element ([Windows.Automation.ValuePattern])
        if (-not $pattern) { throw "it does not take text: $(Format-Element $element)" }
        $pattern.SetValue($Text)
    }
}
function Assert-UiElement([hashtable]$Selector, [hashtable]$Is, [int]$Seconds = 5) {
    $expected = ($Is.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value)" }) -join ' '
    Invoke-Step 'assert' "$(Format-Selector $Selector) is $expected" {
        $element = Find-One $Selector $Seconds
        foreach ($key in $Is.Keys) {
            $read = switch ($key) {
                'Text' { { (Get-Pattern $element ([Windows.Automation.ValuePattern])).Current.Value } }
                'Selected' { { (Get-Pattern $element ([Windows.Automation.SelectionItemPattern])).Current.IsSelected } }
                default { throw "cannot check $key" }
            }
            $null = Wait-For { (& $read) -ceq $Is[$key] } "$key is $($Is[$key]), not $(& $read)" $Seconds
        }
    }
}

Export-ModuleMember Start-UiTest, Start-UiApp, Stop-UiApp, Remove-UiApp, Wait-UiElement, Invoke-UiClick, Set-UiText, Assert-UiElement
Export-ModuleMember -Function Invoke-Step, Complete-Trace
