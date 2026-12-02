//=============================================================================
// MenuChoice_AerugoHUDScale: the size of the HUD, from 100% (the size the game picks for the screen) down to 50%, in
// steps of 5 (AerugoSettings.HUDScale; the port draws the HUD that much smaller, anchored to the screen's edges).
// Moving the slider shows the HUD over the paused game at once; it is hidden again when the screen closes. Our own
// code (MIT).
//=============================================================================
class MenuChoice_AerugoHUDScale extends MenuChoice_MouseSensitivity;

var bool bShowedHud;

function SetEnumerators()
{
	local int i;

	for (i = 0; i < numTicks; i++)
		SetEnumeration(i, (50 + i * 5) $ "%");
}

function LoadSetting()
{
	// setting the slider is not moving it: no preview yet
	saveValue = class'AerugoSettings'.default.HUDScale;
	bInitializing = True;
	SetValue(FClamp(saveValue, startValue, endValue));
	bInitializing = False;
}

function SaveSetting()
{
	class'AerugoSettings'.default.HUDScale = int(GetValue() + 0.5);
	class'AerugoSettings'.static.StaticSaveConfig();
}

function CancelSetting()
{
	class'AerugoSettings'.default.HUDScale = int(saveValue);
}

function ResetToDefault()
{
	SetValue(defaultValue);
	class'AerugoSettings'.default.HUDScale = int(defaultValue);
}

event bool ScalePositionChanged(Window scale, int newTickPosition, float newValue, bool bFinal)
{
	local DeusExRootWindow root;

	if (bInitializing)
		return False;
	class'AerugoSettings'.default.HUDScale = int(GetValue() + 0.5);
	// the HUD over the paused game, to see the change (not on the title screen, which has none)
	root = DeusExRootWindow(GetRootWindow());
	if ((root != None) && !bShowedHud && !root.AtIntroMap())
	{
		root.ShowHud(True);
		bShowedHud = True;
	}
	return False;
}

event DestroyWindow()
{
	local DeusExRootWindow root;

	root = DeusExRootWindow(GetRootWindow());
	if (bShowedHud && (root != None) && root.bUIPaused)
		root.ShowHud(False);
	Super.DestroyWindow();
}

defaultproperties
{
	numTicks=11
	startValue=50.0
	endValue=100.0
	defaultValue=100.0
	configSetting=""
	HelpText="The size of the HUD: 100% is the size the game picks for your screen. Move the slider while in a game to see the HUD change."
	actionText="|&HUD Size"
}
