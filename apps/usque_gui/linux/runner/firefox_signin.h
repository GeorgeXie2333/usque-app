#ifndef USQUE_LINUX_FIREFOX_SIGNIN_H_
#define USQUE_LINUX_FIREFOX_SIGNIN_H_

#include <flutter_linux/flutter_linux.h>
#include <gtk/gtk.h>

bool usque_firefox_signin_method(GtkWindow* parent,
                                 FlMethodChannel* channel,
                                 FlMethodCall* call);
void usque_firefox_signin_close();

#endif
