// The computer's answer to a pairing while the iPad still asks its user for the code: it may refuse, or go away, first.
#pragma once
#include <stddef.h>

typedef enum { IPDReplyNone, IPDReplyHere, IPDReplyGone } IPDEarlyReply;

// Never waits. Here: a message of n bytes was read into buf, whole. None: nothing, or only a part of it, has come yet.
// Gone: the connection is over. buf NULL: only whether it is over, nothing is read.
IPDEarlyReply ipd_early_reply(int fd, void *buf, size_t n);
