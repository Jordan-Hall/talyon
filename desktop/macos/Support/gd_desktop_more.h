/*
 * What the desktop engine exports and crates/talyon-desktop-ffi/include/gd_desktop.h
 * does not declare yet. Declaring the same function twice is allowed, so this can go
 * once the main header has it.
 */
#ifndef GD_DESKTOP_MORE_H
#define GD_DESKTOP_MORE_H

/* {"studies":[...]}: every study the engine draws. Free it with gd_desktop_string_free. */
char *gd_desktop_study_catalogue(void);

#endif
