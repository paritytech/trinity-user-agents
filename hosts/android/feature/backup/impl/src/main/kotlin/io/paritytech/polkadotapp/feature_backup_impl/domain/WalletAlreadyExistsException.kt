package io.paritytech.polkadotapp.feature_backup_impl.domain

class WalletAlreadyExistsException(newWallet: NewWallet) :
    IllegalStateException("Cannot create a ${newWallet::class.simpleName} wallet: this device already has a wallet")
